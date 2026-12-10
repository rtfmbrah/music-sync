import { locale, m } from "./i18n"
import type { Job, PlaylistEntry, Source } from "./api"

const numeric = new Intl.NumberFormat(locale)
const date = new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" })

export function number(value: number) {
  return numeric.format(value)
}

const clock = new Intl.DateTimeFormat(locale, { timeStyle: "medium" })

function toDate(value: string | number) {
  return new Date(typeof value === "number" && Math.abs(value) < 1e12 ? value * 1000 : value)
}

/** "15:21:46", the time of day of a job step. */
export function formatClock(value: string | number) {
  const parsed = toDate(value)
  return Number.isNaN(parsed.getTime()) ? "" : clock.format(parsed)
}

/** "3 min 23 s" between two times; empty when either is unknown. */
export function formatDuration(from: string | number, to: string | number) {
  const seconds = Math.round((toDate(to).getTime() - toDate(from).getTime()) / 1000)
  if (!Number.isFinite(seconds) || seconds < 0) return ""
  if (seconds < 60) return m.seconds(seconds)
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return m.minutesSeconds(minutes, seconds % 60)
  return m.hoursMinutes(Math.floor(minutes / 60), minutes % 60)
}

const relative = new Intl.RelativeTimeFormat(locale, { numeric: "auto" })

/** "in 5 hours", from `now` to a time ahead, in the largest unit that keeps it short. */
export function formatRelative(value: string | number, now = Date.now()) {
  const minutes = Math.round((toDate(value).getTime() - now) / 60_000)
  if (!Number.isFinite(minutes)) return ""
  if (Math.abs(minutes) < 90) return relative.format(minutes, "minute")
  const hours = Math.round(minutes / 60)
  if (Math.abs(hours) < 36) return relative.format(hours, "hour")
  return relative.format(Math.round(hours / 24), "day")
}

/** "3:31", a track's length. */
export function trackLength(seconds: number) {
  const whole = Math.max(0, Math.round(seconds))
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`
}

export function formatDate(value: string | number) {
  const time = typeof value === "number" && Math.abs(value) < 1e12 ? value * 1000 : value
  const parsed = new Date(time)
  return Number.isNaN(parsed.getTime()) ? m.unknownTime : date.format(parsed)
}

export function sourceName(source: Source) {
  if (source.name)
    return source.name

  try {
    const url = new URL(source.url)
    return url.searchParams.get(source.kind === "playlist" ? "list" : "v")
      || url.pathname.split("/").at(-1) || m.source
  } catch {
    return m.source
  }
}

const jobLabels: Record<string, string> = {
  queued: m.queued, pending: m.queued, running: m.jobRunning, succeeded: m.complete,
  success: m.complete, complete: m.complete, completed: m.complete, done: m.complete, failed: m.failed,
  error: m.failed, partial: m.partial, unavailable: m.someUnavailable, interrupted: m.interrupted,
  cooldown: m.cooldown, skipped: m.skipped, cancelled: m.cancelled, paused: m.jobPaused, stopped: m.jobStopped,
}

export function jobLabel(status: string) {
  return jobLabels[status] ?? status
}

const jobPhases: Record<string, string> = {
  discovery: m.phaseDiscovery, acquire: m.phaseAcquire, publish: m.phasePublish,
  scan: m.phaseScan, import: m.phaseImport, playlists: m.phasePlaylists, library: m.phaseLibrary,
  releases: m.phaseReleases, artwork: m.phaseArtwork, lyrics: m.phaseLyrics, loudness: m.phaseLoudness,
}

export function phaseLabel(phase: string) {
  return jobPhases[phase] ?? phase
}

export function jobTitle(job: Job, sources: Source[]) {
  if (job.kind === "import")
    return m.importJob
  if (job.kind === "library")
    return m.libraryMoveJob
  if (job.source_id == null)
    return m.allSources
  const source = sources.find(item => item.id === job.source_id)
  return source ? sourceName(source) : m.removedSource
}

export function isActive(job: Job) {
  return ["queued", "pending", "running", "paused"].includes(job.status)
}

/** Where a playlist entry leads: the library track it plays, or the review of a track YouTube
 * no longer offers. A track still to download leads nowhere. */
export function entryLink(entry: Pick<PlaylistEntry, "asset" | "missing" | "track_id">) {
  if (entry.asset) return `/library?track=${encodeURIComponent(entry.asset)}`
  if (entry.missing === "unavailable") return `/review?track=${encodeURIComponent(entry.track_id)}`
  return undefined
}

/** The kind of source a YouTube link names: a playlist page, else a track when it names a video,
 * else a playlist when it names a list. Follows the server's reading of the link. */
export function linkKind(value: string): "playlist" | "track" | undefined {
  try {
    const url = new URL(value.trim())
    if (url.pathname === "/playlist") return "playlist"
    if (videoId(value)) return "track"
    return url.searchParams.get("list") ? "playlist" : undefined
  } catch {
    return undefined
  }
}

export function isProblem(job: Job) {
  return ["failed", "error", "interrupted", "partial"].includes(job.status)
}

export function videoId(value: string) {
  const raw = value.trim()
  const valid = /^[A-Za-z0-9_-]{11}$/
  if (valid.test(raw))
    return raw

  try {
    const link = new URL(raw)
    if (link.protocol !== "https:" || link.username || link.password || link.port)
      return null
    let id: string | null = null
    if (link.hostname === "youtu.be")
      id = link.pathname.slice(1)
    else if (["youtube.com", "www.youtube.com", "music.youtube.com", "m.youtube.com"].includes(link.hostname))
      id = link.pathname === "/watch" ? link.searchParams.get("v") : (link.pathname.match(/^\/shorts\/([^/]+)$/)?.[1] ?? null)
    return id && valid.test(id) ? id : null
  } catch {
    return null
  }
}

export function sourceError(value: string, kind: Source["kind"]) {
  if (!value.trim())
    return m.enterYoutubeUrl

  try {
    const url = new URL(value.trim())
    const youtube = ["youtube.com", "www.youtube.com", "music.youtube.com", "m.youtube.com", "youtu.be"]
    if (url.protocol !== "https:" || url.username || url.password || url.port || !youtube.includes(url.hostname))
      return m.validYoutubeUrl
    if (kind === "playlist" && !url.searchParams.get("list"))
      return m.missingPlaylistId
    if (kind === "track" && !videoId(value))
      return m.missingTrackId
    return true
  } catch {
    return m.validYoutubeUrl
  }
}

/** Why a playlist track is not in the library, or nothing when it is. */
export function missingLabel(missing: PlaylistEntry["missing"]) {
  return missing === "unavailable" ? m.trackUnavailable : missing === "pending" ? m.notDownloaded : ""
}
