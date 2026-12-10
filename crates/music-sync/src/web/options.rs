//! Settings → Connections and Library: Navidrome, YouTube pacing and the lookups a sync makes.
//! Each value says whether the environment sets it. Those the environment sets cannot be
//! changed here. Passwords and tokens are written only: the view says whether one is stored,
//! never what it is.

use std::path::Path;

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use music_sync_adapters::navidrome::server_url;
use music_sync_app::ports::Error;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Web, blocked, failure};
use crate::{
    config::{Config, MIN_COOLDOWN_SECONDS, MIN_HOURLY_BUDGET, MIN_PACE_SECONDS, var},
    stored::{Secret, Stored},
};

/// A request the settings refuse, with the reason shown next to the setting.
enum Refusal {
    FromEnvironment,
    Invalid(&'static str),
    Failed(Error),
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        match self {
            Self::FromEnvironment => (
                StatusCode::CONFLICT,
                Json(json!({"message": "Set by environment variables."})),
            )
                .into_response(),
            Self::Invalid(message) => {
                (StatusCode::BAD_REQUEST, Json(json!({"message": message}))).into_response()
            }
            Self::Failed(error) => failure(error),
        }
    }
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

fn setting(value: impl Serialize, name: &str) -> Value {
    json!({"value": value, "env": var::set(name)})
}

fn view(config: &Config) -> Value {
    let state = &config.state;
    let sign_in_env = Config::navidrome_sign_in_from_env();
    let (kind, user) = if sign_in_env {
        let kind = if var::set(var::NAVIDROME_API_KEY_FILE) {
            "key"
        } else {
            "password"
        };
        (Some(kind), std::env::var(var::NAVIDROME_USER).ok())
    } else if Secret::NavidromeApiKey.stored(state) {
        (Some("key"), None)
    } else {
        let user = config.stored.navidrome_user.clone();
        (user.is_some().then_some("password"), user)
    };
    let prefix = std::env::var(var::NAVIDROME_LIBRARY_PREFIX)
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| config.stored.navidrome_library_prefix.clone());
    json!({
        "youtube": {
            "youtube_music": setting(config.youtube_music, var::YOUTUBE_MUSIC),
            "pace_seconds": setting(config.pacing.minimum_interval.as_secs(), var::PACE_SECONDS),
            "hourly_budget": setting(config.pacing.hourly_requests, var::HOURLY_BUDGET),
            "cooldown_seconds": setting(config.pacing.cooldown.as_secs(), var::COOLDOWN_SECONDS),
        },
        "navidrome": {
            "url": setting(&config.navidrome, var::NAVIDROME_URL),
            "library_prefix": setting(prefix, var::NAVIDROME_LIBRARY_PREFIX),
            "sign_in": {
                "env": sign_in_env,
                "kind": kind,
                "user": user,
                "password_stored": Secret::NavidromePassword.stored(state),
                "api_key_stored": Secret::NavidromeApiKey.stored(state),
            },
            "jellyfin_token": {
                "env": var::set(var::NAVIDROME_JELLYFIN_TOKEN_FILE),
                "stored": Secret::JellyfinToken.stored(state),
            },
            "publish": setting(config.publish, var::NAVIDROME_PUBLISH),
            "ready": config.nav_client().is_ok_and(|client| client.is_some()),
        },
        "library": {
            "lyrics": setting(config.lyrics, var::LYRICS),
            "deezer": setting(config.deezer, var::DEEZER),
            "playlist_files": setting(config.playlist_files, var::PLAYLIST_FILES),
        },
    })
}

pub(super) async fn options(State(web): State<Web>) -> Response {
    match blocked(move || Ok(view(&web.running().config))).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => failure(error),
    }
}

/// Changes to the settings. A missing field stays as it is. An empty text removes a stored
/// value, so the environment or the default applies again.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct OptionsInput {
    youtube_music: Option<bool>,
    lyrics: Option<bool>,
    deezer: Option<bool>,
    playlist_files: Option<bool>,
    pace_seconds: Option<u64>,
    hourly_budget: Option<u64>,
    cooldown_seconds: Option<u64>,
    navidrome_url: Option<String>,
    navidrome_library_prefix: Option<String>,
    navidrome_user: Option<String>,
    navidrome_password: Option<String>,
    navidrome_api_key: Option<String>,
    jellyfin_token: Option<String>,
    navidrome_publish: Option<bool>,
}

impl OptionsInput {
    /// Clears the passwords and tokens in this request from memory.
    fn wipe(self) {
        for value in [
            self.navidrome_password,
            self.navidrome_api_key,
            self.jellyfin_token,
        ]
        .into_iter()
        .flatten()
        {
            value.into_bytes().fill(0);
        }
    }
}

pub(super) async fn save_options(
    State(web): State<Web>,
    Json(input): Json<OptionsInput>,
) -> Response {
    match blocked(move || Ok(apply(&web, input))).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(refusal)) => refusal.into_response(),
        Err(error) => failure(error),
    }
}

fn apply(web: &Web, input: OptionsInput) -> Result<Value, Refusal> {
    let _settings = web
        .settings
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let result = change(web, &input);
    input.wipe();
    // A refused request may still have stored some of its changes.
    web.reload()?;
    result?;
    Ok(view(&web.running().config))
}

fn change(web: &Web, input: &OptionsInput) -> Result<(), Refusal> {
    refused(input)?;
    let config = web.running().config;
    let state = &config.state;
    let mut stored: Stored = config.stored.clone();
    navidrome(&mut stored, state, input)?;
    stored.youtube_music = input.youtube_music.or(stored.youtube_music);
    stored.lyrics = input.lyrics.or(stored.lyrics);
    stored.deezer = input.deezer.or(stored.deezer);
    stored.playlist_files = input.playlist_files.or(stored.playlist_files);
    stored.pace_seconds = input.pace_seconds.or(stored.pace_seconds);
    stored.hourly_budget = input.hourly_budget.or(stored.hourly_budget);
    stored.cooldown_seconds = input.cooldown_seconds.or(stored.cooldown_seconds);
    stored.navidrome_publish = input.navidrome_publish.or(stored.navidrome_publish);
    let publish_unready = stored.navidrome_publish == Some(true)
        && !var::set(var::NAVIDROME_PUBLISH)
        && !navidrome_complete(&stored, state);
    if publish_unready {
        stored.navidrome_publish = Some(false);
    }
    stored.save(state)?;
    if publish_unready {
        return Err(Refusal::Invalid(
            "Add the address, the library path and a sign-in before publishing.",
        ));
    }
    Ok(())
}

/// Refuses a change to what the environment sets, and pacing below the service's minimum.
fn refused(input: &OptionsInput) -> Result<(), Refusal> {
    let sign_in = input.navidrome_user.is_some()
        || input.navidrome_password.is_some()
        || input.navidrome_api_key.is_some();
    let locked = [
        (input.youtube_music.is_some(), var::YOUTUBE_MUSIC),
        (input.lyrics.is_some(), var::LYRICS),
        (input.deezer.is_some(), var::DEEZER),
        (input.playlist_files.is_some(), var::PLAYLIST_FILES),
        (input.pace_seconds.is_some(), var::PACE_SECONDS),
        (input.hourly_budget.is_some(), var::HOURLY_BUDGET),
        (input.cooldown_seconds.is_some(), var::COOLDOWN_SECONDS),
        (input.navidrome_url.is_some(), var::NAVIDROME_URL),
        (
            input.navidrome_library_prefix.is_some(),
            var::NAVIDROME_LIBRARY_PREFIX,
        ),
        (
            input.jellyfin_token.is_some(),
            var::NAVIDROME_JELLYFIN_TOKEN_FILE,
        ),
        (input.navidrome_publish.is_some(), var::NAVIDROME_PUBLISH),
    ];
    if locked.iter().any(|(asked, name)| *asked && var::set(name))
        || (sign_in && Config::navidrome_sign_in_from_env())
    {
        return Err(Refusal::FromEnvironment);
    }
    if input
        .pace_seconds
        .is_some_and(|value| value < MIN_PACE_SECONDS)
    {
        return Err(Refusal::Invalid(
            "Wait at least 5 seconds between requests.",
        ));
    }
    if input
        .hourly_budget
        .is_some_and(|value| value < MIN_HOURLY_BUDGET)
    {
        return Err(Refusal::Invalid("Allow at least 1 request an hour."));
    }
    if input
        .cooldown_seconds
        .is_some_and(|value| value < MIN_COOLDOWN_SECONDS)
    {
        return Err(Refusal::Invalid("Pause for at least 1 minute."));
    }
    Ok(())
}

/// The address, library path and sign-in. A new address forgets the sign-in given for the
/// old one.
fn navidrome(stored: &mut Stored, state: &Path, input: &OptionsInput) -> Result<(), Refusal> {
    let text = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .map(|value| (!value.is_empty()).then(|| value.to_owned()))
    };
    if let Some(url) = text(&input.navidrome_url) {
        if let Some(url) = &url {
            server_url(url).map_err(|_| {
                Refusal::Invalid("Enter an https address. Plain http works only on this machine.")
            })?;
        }
        if url != stored.navidrome_url && stored.navidrome_url.is_some() {
            stored.navidrome_user = None;
            for secret in Secret::NAVIDROME {
                secret.remove(state)?;
            }
        }
        stored.navidrome_url = url;
    }
    if let Some(prefix) = text(&input.navidrome_library_prefix) {
        stored.navidrome_library_prefix = prefix;
    }
    if let Some(user) = text(&input.navidrome_user) {
        stored.navidrome_user = user;
    }
    for (value, secret) in [
        (&input.navidrome_password, Secret::NavidromePassword),
        (&input.navidrome_api_key, Secret::NavidromeApiKey),
        (&input.jellyfin_token, Secret::JellyfinToken),
    ] {
        match value.as_deref() {
            Some("") => secret.remove(state)?,
            Some(value) => secret.store(state, value).map_err(|error| match error {
                Error::Invalid => Refusal::Invalid("Paste it as one line."),
                error => Refusal::Failed(error),
            })?,
            None => {}
        }
    }
    Ok(())
}

/// Whether publishing has an address, a library path and a sign-in to work with.
fn navidrome_complete(stored: &Stored, state: &Path) -> bool {
    let url = var::set(var::NAVIDROME_URL) || stored.navidrome_url.is_some();
    let prefix =
        var::set(var::NAVIDROME_LIBRARY_PREFIX) || stored.navidrome_library_prefix.is_some();
    let sign_in = Config::navidrome_sign_in_from_env()
        || Secret::NavidromeApiKey.stored(state)
        || (stored.navidrome_user.is_some() && Secret::NavidromePassword.stored(state));
    url && prefix && sign_in
}

/// Forgets the Navidrome connection the Web UI stored. What the environment sets stays.
pub(super) async fn forget_navidrome(State(web): State<Web>) -> Response {
    let forget = move || -> Result<Value, Refusal> {
        let _settings = web
            .settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let config = web.running().config;
        for secret in Secret::NAVIDROME {
            secret.remove(&config.state)?;
        }
        Stored {
            navidrome_url: None,
            navidrome_library_prefix: None,
            navidrome_user: None,
            navidrome_publish: None,
            ..config.stored.clone()
        }
        .save(&config.state)?;
        web.reload()?;
        Ok(view(&web.running().config))
    };
    match blocked(move || Ok(forget())).await {
        Ok(Ok(value)) => Json(value).into_response(),
        Ok(Err(refusal)) => refusal.into_response(),
        Err(error) => failure(error),
    }
}

/// Asks Navidrome for its version with the current sign-in. Nothing is written.
pub(super) async fn check_navidrome(State(web): State<Web>) -> Response {
    let check = move || {
        let client = web.running().config.nav_client()?.ok_or(Error::NotFound)?;
        Ok(json!({"version": client.ping()?}))
    };
    match blocked(check).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => failure(error),
    }
}
