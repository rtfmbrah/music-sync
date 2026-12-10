import type { Page } from "@playwright/test"
import type { Asset, Candidate, Job, Metadata, Playlist, PlaylistEditEntry, Source, SourceInput } from "../../src/lib/api"

export const coverUrl = "/api/library/AAAAAAA0001/cover?v=1"
// A 1×1 PNG stands in for a track's cover preview.
export const coverImage = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64")
// Two seconds of silent 8 kHz mono WAV stand in for a track's audio.
export function silentWav(seconds = 2) {
  const samples = 8000 * seconds
  const wav = Buffer.alloc(44 + samples)
  wav.write("RIFF", 0); wav.writeUInt32LE(36 + samples, 4); wav.write("WAVEfmt ", 8)
  wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22)
  wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(8000, 28); wav.writeUInt16LE(1, 32); wav.writeUInt16LE(8, 34)
  wav.write("data", 36); wav.writeUInt32LE(samples, 40); wav.fill(128, 44)
  return wav
}
export const upstream = [
  { id: "source-a", track_id: "AAAAAAA0001", title: "Morning Cut", cover_url: coverUrl },
  { id: "source-b", track_id: "BBBBBBB0002", title: "Evening Edit" },
]

// Twelve tracks; the third is unavailable on YouTube and the fourth not downloaded yet.
export const longList = Array.from({ length: 12 }, (_, index) => ({
  id: `long-${index + 1}`, track_id: `L${String(index + 1).padStart(10, "0")}`, title: `Track ${index + 1}`,
  missing: index === 2 ? "unavailable" as const : index === 3 ? "pending" as const : null,
}))

/** The states a test can switch the mocked service into; all are off by default. */
export interface MockOptions {
  /** The playlist is `longList` instead of `upstream`. */
  long?: boolean
  /** No cookie file is configured yet. */
  noCookies?: boolean
  /** The first playlist save meets a newer revision and fails with a conflict. */
  stale?: boolean
  /** The playlist holds the first track twice. */
  duplicates?: boolean
  /** YouTube reports this many tracks for an unusual snapshot. */
  suspectCount?: number
  /** One finished job is in the history. */
  history?: boolean
  /** The schedule's interval in seconds. */
  interval?: number
  /** Review holds two suggestions for one track and one for another. */
  groupedCandidates?: boolean
  /** An imported playlist is a second source. */
  local?: boolean
  /** Lyrics of the library track. */
  lyrics?: string
  /** Track covers the playlist shows until it has its own. */
  collage?: string[]
  /** One finished sync with its steps is in the history. */
  steps?: boolean
  /** The library track's artist. */
  artist?: string
  /** Review holds a deleted video. */
  deleted?: boolean
  /** YouTube rejected the cookies. */
  cookiesRejected?: boolean
  /** Navidrome is set up with a stored password, and these settings come from the environment. */
  navidrome?: boolean
  envSet?: ("lyrics" | "pace_seconds" | "navidrome_url")[]
}

/**
 * Serves the app's REST interface from memory for one page: synthetic sources, playlists, library,
 * jobs, review groups and settings. Options switch in the states a test needs. Returns the list
 * of writes the page made, in order.
 */
export async function mockApi(page: Page, options: MockOptions = {}) {
  let sources: Source[] = [{ id: 1, name: "Abendmix", kind: "playlist", url: "https://music.youtube.com/playlist?list=PLsynthetic" }]
  if (options.local) sources.push({ id: 7, name: "Road Trip", kind: "local", url: "/srv/music/_playlists/Road Trip.m3u", tracks: 2, missing: 0 })
  let libraryPath = "/srv/music-sync/library"
  let jobs: Job[] = options.history ? [{ id: 3, status: "complete" }] : []
  if (options.steps) jobs = [{
    id: 5, kind: "sync", source_id: null, status: "complete", message: "Sync complete",
    started_at: "2026-12-09T15:21:46Z", completed_at: "2026-12-09T15:25:09Z",
    steps: [
      { kind: "source", source_id: 1, outcome: "done", summary: "2 new tracks", started_at: "2026-12-09T15:21:46Z", finished_at: "2026-12-09T15:22:15Z" },
      { kind: "releases", outcome: "done", summary: "0 tracks moved to their album, 14 genres added", started_at: "2026-12-09T15:22:15Z", finished_at: "2026-12-09T15:22:40Z" },
      { kind: "lyrics", outcome: "waiting", summary: "Found for 46 of 100 tracks. LRCLIB asked to wait.", started_at: "2026-12-09T15:22:41Z", finished_at: "2026-12-09T15:25:08Z" },
    ],
  }]
  let schedule = { enabled: false, interval_seconds: options.interval ?? 3600, cron: null as string | null, next_run_at: null as string | null }
  const baseline = options.long ? longList : options.duplicates ? [...upstream, { ...upstream[0], id: "source-a-repeat" }] : upstream
  let playlist: Playlist = { upstream: baseline, effective: baseline, has_overlay: false, revision: "before", suspect_count: options.suspectCount, collage: options.collage, youtube_cover: false }
  if (options.collage) sources[0].collage = options.collage
  const assets: Asset[] = [{ id: "AAAAAAA0001", title: "Morning Cut", artist: options.artist ?? "Example Artist", album: "Example release", path: "Artists/Example Artist/Example release/Morning Cut.opus", cover_url: coverUrl }]
  let lyrics = options.lyrics ?? null
  assets[0].has_lyrics = !!lyrics
  const candidates: Candidate[] = [{ id: 4, title: "Night Version", artist: "Example Artist", source_track_id: "AAAAAAA0001", track_id: "CCCCCCC0003",
    reason: "Matching audio fingerprint. Review the recording and release.", status: "pending", duration_secs: 213, original_duration_secs: 212 }]
  if (options.groupedCandidates) candidates.push(
    { id: 5, title: "Other Version", source_track_id: "AAAAAAA0001", track_id: "DDDDDDD0004", status: "pending", duration_secs: 260 },
    { id: 6, title: "Unrelated Version", source_track_id: "EEEEEEE0005", track_id: "FFFFFFF0006", status: "pending" },
  )
  const writes: unknown[] = []
  let cookiesConfigured = !options.noCookies
  const env = new Set(options.envSet ?? [])
  const set = <T>(value: T, name: string) => ({ value, env: env.has(name as never) })
  // The service's settings. Secrets are only ever reported as stored.
  const settings = {
    youtube_music: true, lyrics: true, deezer: true, playlist_files: true,
    pace_seconds: 8, hourly_budget: 250, cooldown_seconds: 1800,
    navidrome_url: options.navidrome ? "https://navidrome.example.test" : null as string | null,
    navidrome_library_prefix: options.navidrome ? "/music" : null as string | null,
    navidrome_user: options.navidrome ? "listener" : null as string | null,
    navidrome_publish: false,
  }
  const secrets = new Set<string>(options.navidrome ? ["navidrome_password"] : [])
  const ready = () => !!settings.navidrome_url && !!settings.navidrome_library_prefix
    && (secrets.has("navidrome_api_key") || (!!settings.navidrome_user && secrets.has("navidrome_password")))
  const optionsView = () => ({
    youtube: {
      youtube_music: set(settings.youtube_music, "youtube_music"), pace_seconds: set(settings.pace_seconds, "pace_seconds"),
      hourly_budget: set(settings.hourly_budget, "hourly_budget"), cooldown_seconds: set(settings.cooldown_seconds, "cooldown_seconds"),
    },
    navidrome: {
      url: set(settings.navidrome_url, "navidrome_url"), library_prefix: set(settings.navidrome_library_prefix, "navidrome_library_prefix"),
      sign_in: { env: false, kind: secrets.has("navidrome_api_key") ? "key" : settings.navidrome_user ? "password" : null, user: settings.navidrome_user,
        password_stored: secrets.has("navidrome_password"), api_key_stored: secrets.has("navidrome_api_key") },
      jellyfin_token: { env: false, stored: secrets.has("jellyfin_token") },
      publish: set(settings.navidrome_publish, "navidrome_publish"), ready: ready(),
    },
    library: { lyrics: set(settings.lyrics, "lyrics"), deezer: set(settings.deezer, "deezer"), playlist_files: set(settings.playlist_files, "playlist_files") },
  })
  // A synthetic file system of the machine that runs the service.
  const tree: Record<string, string[]> = {
    "/": ["home", "srv"],
    "/home": [],
    "/srv": ["music", "music-sync"],
    "/srv/music": [".stash", "Albums", "Singles"],
    "/srv/music-sync": ["library"],
    "/srv/music-sync/library": [],
    "/srv/music/.stash": [], "/srv/music/Albums": [], "/srv/music/Singles": [],
  }

  await page.route("**/api/**", async (route) => {
    const request = route.request()
    const path = new URL(request.url()).pathname
    const method = request.method()
    const noContent = () => route.fulfill({ status: 204 })

    if (path === "/api/sources") {
      if (method === "POST") {
        // The service reads the kind from the link.
        const input = request.postDataJSON() as SourceInput
        const source: Source = { ...input, kind: input.kind ?? (/youtu\.be|[?&]v=/.test(input.url) ? "track" : "playlist"), id: 2 }
        sources = [...sources, source]
        return route.fulfill({ status: 201, json: source })
      }
      return route.fulfill({ json: sources })
    }
    if (path === "/api/sources/2") {
      if (method === "PUT") writes.push({ source: 2, ...request.postDataJSON() })
      sources = method === "DELETE" ? sources.filter(source => source.id !== 2)
        : sources.map(source => source.id === 2 ? { ...source, ...request.postDataJSON() } : source)
      return noContent()
    }
    if (path === "/api/sources/7/playlist")
      return route.fulfill({ json: { upstream: baseline, effective: baseline, has_overlay: false, revision: "local" } })
    if (path === "/api/settings/library") {
      if (method === "PUT") {
        writes.push(request.postDataJSON())
        libraryPath = request.postDataJSON().path
        jobs = [{ id: 10, kind: "library", status: "complete", message: "Library now at the new folder." }]
        return route.fulfill({ json: { id: 10 } })
      }
      return route.fulfill({ json: { path: libraryPath } })
    }
    if (path === "/api/sources/1/playlist") {
      if (method === "DELETE") {
        if (new URL(request.url()).searchParams.get("revision") !== playlist.revision)
          return route.fulfill({ status: 409, json: { message: "The revision is out of date." } })
        playlist = { upstream: baseline, effective: baseline, has_overlay: false, revision: "reset" }
        return noContent()
      }
      if (method === "PUT") {
        const { revision, entries } = request.postDataJSON() as { revision: string; entries: PlaylistEditEntry[] }
        writes.push({ revision, entries })
        if ((options.stale && playlist.revision === "before") || revision !== playlist.revision) {
          playlist.revision = "changed"
          return route.fulfill({ status: 409, json: { message: "The revision is out of date." } })
        }
        playlist = { upstream: baseline, effective: entries.map(({ id, track_id }, index) => ({
          id: id ?? `result-${index}`, track_id, title: baseline.find(entry => entry.track_id === track_id)?.title,
        })), has_overlay: true, revision: "after" }
        return noContent()
      }
      return route.fulfill({ json: playlist })
    }
    if (path === "/api/sources/1/accept-snapshot" && method === "POST") {
      writes.push("accepted-snapshot")
      playlist.suspect_count = null
      return noContent()
    }
    if (path === "/api/folders") {
      let folder = new URL(request.url()).searchParams.get("path") ?? ""
      if (!folder.startsWith("/") || folder.split("/").includes(".."))
        return route.fulfill({ status: 400, json: { message: "Enter an absolute path without . or .. parts." } })
      while (!(folder in tree)) folder = folder.replace(/\/[^/]*$/, "") || "/"
      const parent = folder === "/" ? null : folder.replace(/\/[^/]*$/, "") || "/"
      return route.fulfill({ json: { path: folder, parent, truncated: false, folders: tree[folder].map(name =>
        ({ name, path: `${folder === "/" ? "" : folder}/${name}`, hidden: name.startsWith(".") })) } })
    }
    if (path === "/api/settings/cookies" && method === "PUT") {
      const { content } = request.postDataJSON() as { content: string }
      if (!content.startsWith("# Netscape HTTP Cookie File"))
        return route.fulfill({ status: 400, json: { message: "This is not a Netscape cookie export." } })
      writes.push({ cookies: content })
      cookiesConfigured = true
      return noContent()
    }
    if (path === "/api/library/AAAAAAA0001/audio")
      return route.fulfill({ contentType: "audio/wav", body: silentWav() })
    if (path === "/api/library/AAAAAAA0001/cover") {
      if (method === "PUT") {
        writes.push({ trackCover: request.headers()["content-type"], size: request.postDataBuffer()?.length })
        return noContent()
      }
      return route.fulfill({ contentType: "image/png", body: coverImage })
    }
    if (path === "/api/sources/1/cover") {
      if (method === "PUT") {
        writes.push({ sourceCover: request.headers()["content-type"] })
        Object.assign(playlist, { cover_url: "/api/sources/1/cover?v=2", own_cover: true, youtube_cover: false, collage: [] })
        return noContent()
      }
      if (method === "DELETE") {
        writes.push("reset-cover")
        Object.assign(playlist, { cover_url: null, own_cover: false, youtube_cover: false, collage: options.collage })
        return noContent()
      }
      return route.fulfill({ contentType: "image/png", body: coverImage })
    }
    if (path === "/api/sources/1/cover/youtube" && method === "PUT") {
      writes.push("youtube-cover")
      Object.assign(playlist, { cover_url: "/api/sources/1/cover?v=3", own_cover: false, youtube_cover: true, collage: [] })
      return noContent()
    }
    if (path === "/api/status")
      return route.fulfill({ json: { tracks: assets.length, albums: 1, assets, settings: {
        cookies_configured: cookiesConfigured, navidrome_configured: settings.navidrome_publish && ready(), sync_interval_seconds: 21_600,
        cookies_rejected_at: options.cookiesRejected ? "2026-12-09T19:00:00+00:00" : null,
        log_file: "/state/music-sync/sync.log",
      } } })
    if (path === "/api/settings/options") {
      if (method === "PUT") {
        const change = request.postDataJSON() as Record<string, unknown>
        writes.push({ options: Object.fromEntries(Object.entries(change).map(([key, value]) =>
          [key, /password|key|token/.test(key) && value ? "(secret)" : value])) })
        if (Object.keys(change).some(key => env.has(key as never)))
          return route.fulfill({ status: 409, json: { message: "Set by environment variables." } })
        if (typeof change.navidrome_url === "string" && change.navidrome_url && !change.navidrome_url.startsWith("https://"))
          return route.fulfill({ status: 400, json: { message: "Enter an https address. Plain http works only on this machine." } })
        if (typeof change.navidrome_url === "string" && change.navidrome_url !== settings.navidrome_url) {
          secrets.clear()
          settings.navidrome_user = null
        }
        for (const [key, value] of Object.entries(change)) {
          if (["navidrome_password", "navidrome_api_key", "jellyfin_token"].includes(key)) {
            if (value) secrets.add(key)
            else secrets.delete(key)
          } else {
            (settings as Record<string, unknown>)[key] = value === "" ? null : value
          }
        }
        if (change.navidrome_publish && !ready()) {
          settings.navidrome_publish = false
          return route.fulfill({ status: 400, json: { message: "Add the address, the library path and a sign-in before publishing." } })
        }
      }
      return route.fulfill({ json: optionsView() })
    }
    if (path === "/api/settings/navidrome" && method === "DELETE") {
      writes.push("forget-navidrome")
      Object.assign(settings, { navidrome_url: null, navidrome_library_prefix: null, navidrome_user: null, navidrome_publish: false })
      secrets.clear()
      return route.fulfill({ json: optionsView() })
    }
    if (path === "/api/settings/navidrome/check")
      return ready() ? route.fulfill({ json: { version: "0.65.0" } }) : route.fulfill({ status: 404, json: { message: "Not found." } })
    if (path === "/api/settings/schedule") {
      if (method === "PUT") {
        writes.push(request.postDataJSON())
        // The server reads cron expressions; five fields stand in for that here.
        if (request.postDataJSON().cron && request.postDataJSON().cron.split(/\s+/).length !== 5)
          return route.fulfill({ status: 400, json: { message: "Invalid input." } })
        schedule = { ...request.postDataJSON(), next_run_at: "2026-12-08T12:00:00Z" }
      }
      return route.fulfill({ json: schedule })
    }
    if (path === "/api/jobs") {
      if (method === "DELETE") { writes.push("cleared-history"); jobs = jobs.filter(job => job.status === "running"); return noContent() }
      const current = jobs
      return route.fulfill({ json: current })
    }
    if (path === "/api/sync") {
      const { source_id } = request.postDataJSON()
      const job = { id: 5, source_id, status: "running", current: 1, total: 3 }
      jobs = [job]
      writes.push({ source_id })
      return route.fulfill({ status: 202, json: job })
    }
    if (path === "/api/candidates")
      return route.fulfill({ json: candidates })
    if (path === "/api/review") {
      // Grouped like the service: tracks with a pending suggestion first, newest suggestion first.
      const tracks = new Set(candidates.map(candidate => candidate.source_track_id))
      if (options.deleted) tracks.add("DELETED0001")
      const groups = [...tracks].map(track_id => {
        const asset = assets.find(item => item.id === track_id)
        const deleted = track_id === "DELETED0001"
        return { track_id, title: deleted ? "[Deleted video]" : asset?.title, artist: asset?.artist, duration_secs: asset ? 212 : null,
          sources: asset || deleted ? [1] : [], hidden: 0, after: deleted ? "Morning Cut" : null,
          candidates: candidates.filter(candidate => candidate.source_track_id === track_id).reverse() }
      })
      const open = (group: (typeof groups)[number]) => !group.candidates.some(c => c.status === "approved")
      return route.fulfill({ json: groups.sort((a, b) => Number(!open(a)) - Number(!open(b))) })
    }
    const search = path.match(/^\/api\/review\/([^/]+)\/search$/)
    if (search && method === "POST") {
      candidates.push({ id: 91, title: "Found Again", artist: "Example Artist", source_track_id: search[1], track_id: "GGGGGGG0007", status: "pending", duration_secs: 212 })
      return route.fulfill({ json: { found: 1 } })
    }
    const replacement = path.match(/^\/api\/review\/([^/]+)\/replacement$/)
    if (replacement && method === "POST") {
      const { video } = request.postDataJSON()
      writes.push({ replacement: replacement[1], video })
      if (!String(video).includes("CHOSEN00001"))
        return route.fulfill({ status: 400, json: { message: "Invalid link or input." } })
      const chosen = { id: 90, source_track_id: replacement[1], track_id: "CHOSEN00001", title: "Hand-picked Song", artist: "Picked Artist",
        reason: "Chosen by hand.", status: "approved", duration_secs: 200 }
      candidates.push(chosen)
      return route.fulfill({ json: chosen })
    }
    const fromLibrary = path.match(/^\/api\/review\/([^/]+)\/library$/)
    if (fromLibrary && method === "POST") {
      const { track } = request.postDataJSON()
      writes.push({ library: fromLibrary[1], track })
      const asset = assets.find(item => item.id === track)
      if (!asset) return route.fulfill({ status: 404, json: { message: "The requested item was not found." } })
      const chosen = { id: 92, source_track_id: fromLibrary[1], track_id: asset.id, title: asset.title, artist: asset.artist,
        reason: "Chosen from the library.", status: "approved", duration_secs: 212 }
      candidates.push(chosen)
      return route.fulfill({ json: chosen })
    }
    const upload = path.match(/^\/api\/review\/([^/]+)\/upload$/)
    if (upload && method === "POST") {
      writes.push({ upload: upload[1], name: new URL(request.url()).searchParams.get("name"), size: request.postDataBuffer()?.length })
      const chosen = { id: 93, source_track_id: upload[1], track_id: "local-upload", title: "Uploaded Mix", artist: null,
        reason: "Uploaded by hand.", status: "approved", duration_secs: 10800 }
      candidates.push(chosen)
      return route.fulfill({ json: chosen })
    }
    const decision = path.match(/^\/api\/candidates\/(\d+)$/)
    if (decision && method === "POST") {
      const chosen = candidates.find(candidate => candidate.id === Number(decision[1]))!
      chosen.status = request.postDataJSON().action === "approve" ? "approved" : "dismissed"
      if (chosen.status === "approved")
        candidates.filter(candidate => candidate.id !== chosen.id && candidate.source_track_id === chosen.source_track_id).forEach(candidate => candidate.status = "dismissed")
      return noContent()
    }
    if (path === "/api/library/AAAAAAA0001/lyrics")
      return route.fulfill({ json: { lyrics } })
    if (path === "/api/library/AAAAAAA0001/metadata" && method === "PUT") {
      const { lyrics: written, ...tags } = request.postDataJSON() as Metadata
      writes.push(request.postDataJSON())
      if (written !== undefined) {
        lyrics = written || null
        assets[0].has_lyrics = !!lyrics
      }
      Object.assign(assets[0], tags, { overridden: true })
      return noContent()
    }

    return route.fulfill({ status: 404, json: { message: "Nicht gefunden" } })
  })
  return writes
}
