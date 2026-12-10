import { m } from "./i18n"
export interface Source {
  id: number
  /** Local playlists come from imported M3U files and have no YouTube URL to edit. */
  kind: "playlist" | "track" | "local"
  url: string
  name?: string | null
  cover_url?: string | null
  /** Whether the owner chose the cover. */
  own_cover?: boolean
  /** Whether the YouTube cover is shown; `null` when YouTube has none for this playlist. */
  youtube_cover?: boolean | null
  /** Without a cover, those of the first tracks that have one, for a collage. */
  collage?: string[]
  /** Left out of scheduled syncs. */
  manual_only?: boolean
    /** Entries of the shared playlist, and how many of them are not in the library yet. */
  tracks?: number
  missing?: number
}

export type SourceInput = Pick<Source, "url" | "name"> & { kind?: Source["kind"]; manual_only?: boolean }

export const metadataFields = ["title", "artist", "album", "genre", "lyrics"] as const
export type MetadataField = (typeof metadataFields)[number]
export type Metadata = Partial<Record<MetadataField, string | null>>
/** The tags the tag editor shows as fields; lyrics have their own panel. */
export const tagFields = ["title", "artist", "album", "genre"] as const
export type TagField = (typeof tagFields)[number]

/** A library track. Lyrics are large, so the status only says whether a track has them. */
export type Asset = Partial<Record<TagField, string | null>> & {
  id: string
  has_lyrics?: boolean
  track_id?: string
  title: string
  path: string
  duration_secs?: number | null
  overridden?: boolean
  /** The embedded cover's preview; absent until a sync found one. */
  cover_url?: string | null
}

export interface Status {
  tracks: number
  albums: number
  assets: Asset[]
  settings: {
    cookies_configured: boolean
    cookies_rejected_at?: string | null
    navidrome_configured: boolean
    sync_interval_seconds?: number | null
    log_file?: string | null
  }
}

export interface Schedule {
  enabled: boolean
  interval_seconds: number
  cron?: string | null
  next_run_at: string | null
}

/** A setting and whether an environment variable sets it, so the Web UI cannot change it. */
export interface Setting<T> {
  value: T
  env: boolean
}

/** Settings → Connections and Library. Passwords and tokens are only ever reported as stored. */
export interface Options {
  youtube: {
    youtube_music: Setting<boolean>
    pace_seconds: Setting<number>
    hourly_budget: Setting<number>
    cooldown_seconds: Setting<number>
  }
  navidrome: {
    url: Setting<string | null>
    library_prefix: Setting<string | null>
    sign_in: { env: boolean; kind: "key" | "password" | null; user: string | null; password_stored: boolean; api_key_stored: boolean }
    jellyfin_token: { env: boolean; stored: boolean }
    publish: Setting<boolean>
    ready: boolean
  }
  library: { lyrics: Setting<boolean>; deezer: Setting<boolean>; playlist_files: Setting<boolean> }
}

/** A change to the settings. An empty text removes what was stored. */
export type OptionsChange = Partial<{
  youtube_music: boolean
  lyrics: boolean
  deezer: boolean
  playlist_files: boolean
  pace_seconds: number
  hourly_budget: number
  cooldown_seconds: number
  navidrome_url: string
  navidrome_library_prefix: string
  navidrome_user: string
  navidrome_password: string
  navidrome_api_key: string
  jellyfin_token: string
  navidrome_publish: boolean
}>

export interface PlaylistEntry {
  id: string
  track_id: string
  title?: string | null
  cover_url?: string | null
  /** Why the track is not in the library: YouTube reports it unavailable, or no sync loaded it yet. */
  missing?: "unavailable" | "pending" | null
  /** The library track the entry plays, when it is in the library. */
  asset?: string | null
}

export interface Playlist {
  upstream: PlaylistEntry[]
  effective: PlaylistEntry[]
  revision: string
  cover_url?: string | null
  own_cover?: boolean
  youtube_cover?: boolean | null
  collage?: string[]
  has_overlay: boolean
  suspect_count?: number | null
  remote_conflict?: boolean
}

export type PlaylistEditEntry = { id?: string; track_id: string }

export interface Job {
  id: number
  kind?: "sync" | "import" | "library"
  source_id?: number | null
  status: string
  phase?: string | null
  message?: string | null
  current?: number | null
  total?: number | null
  started_at?: string | number | null
  completed_at?: string | number | null
  steps?: JobStep[]
  /** A pause or stop the owner asked for that the job has not reached yet. */
  requested?: "pause" | "stop" | null
}

/** One step of a job: a source it synced, or a library step after the sources. */
export interface JobStep {
  kind: "source" | "releases" | "artwork" | "lyrics" | string
  source_id?: number | null
  outcome: "running" | "done" | "problem" | "waiting" | string
  summary: string
  started_at: string
  finished_at?: string | null
  /** What happened to single tracks, oldest first; only recent jobs keep them. */
  tracks?: TrackNote[]
}

/** What happened to one track during a step. */
export interface TrackNote {
  track_id: string
  artist?: string | null
  title?: string | null
  outcome: "running" | "done" | "none" | "problem" | "waiting" | string
  detail: string
}

export interface FolderListing {
  path: string
  parent: string | null
  folders: { name: string; path: string; hidden: boolean }[]
  truncated: boolean
}

export interface Candidate {
  id: number
  source_track_id: string
  track_id: string
  title: string
  artist?: string | null
  reason?: string | null
  status: string
  duration_secs?: number | null
  original_duration_secs?: number | null
}

/** A track YouTube no longer offers, with the replacements syncs found for it. */
export interface ReviewGroup {
  track_id: string
  title?: string | null
  artist?: string | null
  duration_secs?: number | null
  sources: number[]
  /** Newest first. */
  candidates: Candidate[]
  /** Dismissed suggestions left out because their title cannot be the track's. */
  hidden?: number
  /** The title listed just before the track, to place a deleted video. */
  after?: string | null
}

export class ApiError extends Error {
  constructor(message: string, readonly status: number) {
    super(message)
  }
}

async function request<T>(path: string, method: string = "GET", body?: unknown): Promise<T> {
  let response: Response

  try {
    response = await fetch(`/api${path}`, {
      method,
      body: body === undefined ? undefined : JSON.stringify(body),
      headers: body === undefined ? { Accept: "application/json" } : {
        Accept: "application/json",
        "Content-Type": "application/json",
      },
      cache: "no-store",
      signal: AbortSignal.timeout(12_000),
    })
  } catch {
    throw new Error(m.responseUnavailable)
  }

  if (response.status === 204)
    return undefined as T

  const isJson = response.headers.get("content-type")?.includes("application/json")
  const data = isJson ? await response.json() : undefined

  if (!response.ok) {
    const message = data?.message
    throw new ApiError(typeof message === "string" && message.length > 0
      ? message : m.requestFailed(response.status), response.status)
  }

  if (!isJson)
    throw new Error(m.unexpectedResponse)

  return data as T
}

/** Largest image the server takes as a cover. */
export const maxCoverBytes = 16 * 1024 * 1024
export const coverTypes = ["image/jpeg", "image/png", "image/webp"]

/** Sends an image the owner chose as a cover; the server crops it to a square. */
async function uploadCover(path: string, file: File): Promise<void> {
  let response: Response
  try {
    response = await fetch(`/api${path}`, {
      method: "PUT",
      body: file,
      headers: { Accept: "application/json", "Content-Type": file.type || "application/octet-stream" },
      cache: "no-store",
      signal: AbortSignal.timeout(60_000),
    })
  } catch {
    throw new Error(m.responseUnavailable)
  }
  if (response.ok) return
  const data = response.headers.get("content-type")?.includes("application/json") ? await response.json() : undefined
  const message = data?.message
  throw new ApiError(typeof message === "string" && message.length > 0
    ? message : m.requestFailed(response.status), response.status)
}

/** Sends an audio file for a missing track; `progress` gets the share sent, from 0 to 1. */
function uploadReplacement(trackId: string, file: File, progress: (share: number) => void): Promise<Candidate> {
  return new Promise((resolve, reject) => {
    const upload = new XMLHttpRequest()
    upload.open("POST", `/api/review/${encodeURIComponent(trackId)}/upload?name=${encodeURIComponent(file.name)}`)
    upload.setRequestHeader("Accept", "application/json")
    upload.setRequestHeader("Content-Type", file.type || "application/octet-stream")
    upload.responseType = "json"
    upload.upload.onprogress = event => { if (event.lengthComputable) progress(event.loaded / event.total) }
    upload.onerror = () => reject(new Error(m.responseUnavailable))
    upload.onload = () => {
      const data = upload.response as { message?: unknown } | null
      if (upload.status >= 200 && upload.status < 300 && data) resolve(data as unknown as Candidate)
      else reject(new ApiError(typeof data?.message === "string" && data.message.length > 0
        ? data.message : m.requestFailed(upload.status), upload.status))
    }
    upload.send(file)
  })
}

export const api = {
  status: () => request<Status>("/status"),
  sources: () => request<Source[]>("/sources"),
  saveSource: (source: SourceInput, id?: number) => id === undefined
    ? request<Source>("/sources", "POST", source)
    : request<Source | void>(`/sources/${id}`, "PUT", source),
  removeSource: (id: number) => request<void>(`/sources/${id}`, "DELETE"),
  controlJob: (id: number, action: "pause" | "resume" | "stop") => request<void>(`/jobs/${id}`, "POST", { action }),
  setSourceCover: (id: number, file: File) => uploadCover(`/sources/${id}/cover`, file),
  resetSourceCover: (id: number) => request<void>(`/sources/${id}/cover`, "DELETE"),
  useYoutubeCover: (id: number) => request<void>(`/sources/${id}/cover/youtube`, "PUT"),
  setTrackCover: (id: string, file: File) => uploadCover(`/library/${encodeURIComponent(id)}/cover`, file),
  playlist: (id: number) => request<Playlist>(`/sources/${id}/playlist`),
  savePlaylist: (id: number, revision: string, entries: PlaylistEditEntry[]) =>
    request<Playlist | void>(`/sources/${id}/playlist`, "PUT", { revision, entries }),
  resetPlaylist: (id: number, revision: string) =>
    request<Playlist | void>(`/sources/${id}/playlist?revision=${encodeURIComponent(revision)}`, "DELETE"),
  acceptSnapshot: (id: number, revision: string) => request<void>(`/sources/${id}/accept-snapshot?revision=${encodeURIComponent(revision)}`, "POST"),
  acceptRemote: (id: number) => request<void>(`/sources/${id}/accept-remote`, "POST"),
  jobs: () => request<Job[]>("/jobs"),
  clearJobs: () => request<void>("/jobs", "DELETE"),
  schedule: () => request<Schedule>("/settings/schedule"),
  saveSchedule: (enabled: boolean, interval_seconds: number, cron: string | null) =>
    request<Schedule>("/settings/schedule", "PUT", { enabled, interval_seconds, cron }),
  libraryDir: () => request<{ path: string }>("/settings/library"),
  moveLibrary: (path: string) => request<Pick<Job, "id">>("/settings/library", "PUT", { path }),
  folders: (path: string) => request<FolderListing>(`/folders?path=${encodeURIComponent(path)}`),
  saveCookies: (content: string) => request<void>("/settings/cookies", "PUT", { content }),
  options: () => request<Options>("/settings/options"),
  saveOptions: (change: OptionsChange) => request<Options>("/settings/options", "PUT", change),
  forgetNavidrome: () => request<Options>("/settings/navidrome", "DELETE"),
  checkNavidrome: () => request<{ version: string | null }>("/settings/navidrome/check", "POST"),
  sync: (source_id?: number) => request<Pick<Job, "id">>("/sync", "POST", { source_id }),
  candidates: () => request<Candidate[]>("/candidates"),
  review: () => request<ReviewGroup[]>("/review"),
  searchReplacements: (trackId: string) =>
    request<{ found: number }>(`/review/${encodeURIComponent(trackId)}/search`, "POST"),
  replaceTrack: (trackId: string, video: string) =>
    request<Candidate>(`/review/${encodeURIComponent(trackId)}/replacement`, "POST", { video }),
  replaceFromLibrary: (trackId: string, track: string) =>
    request<Candidate>(`/review/${encodeURIComponent(trackId)}/library`, "POST", { track }),
  uploadReplacement,
  decideCandidate: (id: number, action: "approve" | "dismiss") => request<void>(`/candidates/${id}`, "POST", { action }),
  lyrics: (id: string) => request<{ lyrics: string | null }>(`/library/${encodeURIComponent(id)}/lyrics`),
  saveMetadata: (id: string, metadata: Metadata) => request<void>(`/library/${encodeURIComponent(id)}/metadata`, "PUT", metadata),
}
