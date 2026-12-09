import { computed, reactive } from "vue"
import type { Asset } from "./api"

const VOLUME_KEY = "music-sync.volume"

// One audio element for the whole UI, so playback continues while the user moves between pages.
export const player = reactive({ queue: [] as Asset[], index: -1, playing: false, time: 0, duration: 0, failed: false, ...savedVolume() })
export const current = computed(() => player.queue[player.index] as Asset | undefined)

let audio: HTMLAudioElement | undefined

function savedVolume() {
  try {
    const saved = JSON.parse(localStorage.getItem(VOLUME_KEY) ?? "{}") as { volume?: unknown, muted?: unknown }
    const volume = typeof saved.volume === "number" && saved.volume >= 0 && saved.volume <= 1 ? saved.volume : 1
    return { volume, muted: saved.muted === true }
  } catch {
    return { volume: 1, muted: false }
  }
}

function applyVolume() {
  if (audio) {
    audio.volume = player.volume
    audio.muted = player.muted
  }
  try {
    localStorage.setItem(VOLUME_KEY, JSON.stringify({ volume: player.volume, muted: player.muted }))
  } catch {
    // Private windows may refuse storage; the volume then lasts for this visit.
  }
}

/** Sets the volume from 0 to 1; raising it from silence also unmutes. */
export function setVolume(volume: number) {
  player.volume = Math.min(1, Math.max(0, volume))
  player.muted = player.volume === 0
  applyVolume()
}

export function toggleMute() {
  player.muted = !player.muted
  if (!player.muted && player.volume === 0) player.volume = 0.5
  applyVolume()
}

function element() {
  if (audio) return audio
  audio = document.createElement("audio")
  audio.preload = "metadata"
  audio.volume = player.volume
  audio.muted = player.muted
  audio.addEventListener("timeupdate", () => { player.time = audio!.currentTime })
  audio.addEventListener("durationchange", () => { player.duration = Number.isFinite(audio!.duration) ? audio!.duration : 0 })
  audio.addEventListener("play", () => { player.playing = true })
  audio.addEventListener("pause", () => { player.playing = false })
  audio.addEventListener("ended", () => { if (player.index < player.queue.length - 1) next() })
  audio.addEventListener("error", () => { player.failed = true; player.playing = false })
  if ("mediaSession" in navigator) {
    navigator.mediaSession.setActionHandler("play", () => void audio?.play())
    navigator.mediaSession.setActionHandler("pause", () => audio?.pause())
    navigator.mediaSession.setActionHandler("previoustrack", previous)
    navigator.mediaSession.setActionHandler("nexttrack", next)
  }
  return audio
}

function load(start = 0) {
  const track = current.value
  if (!track) return
  const media = element()
  player.time = start
  player.duration = 0
  player.failed = false
  media.src = `/api/library/${encodeURIComponent(track.id)}/audio`
  if (start > 0) media.addEventListener("loadedmetadata", () => { media.currentTime = start }, { once: true })
  void media.play().catch(() => { player.playing = false })
  // Lock screens and headphone buttons show and control the same track.
  if ("mediaSession" in navigator && typeof MediaMetadata === "function") {
    navigator.mediaSession.metadata = new MediaMetadata({
      title: track.title,
      artist: track.artist ?? undefined,
      album: track.album ?? undefined,
      artwork: track.cover_url ? [{ src: track.cover_url, sizes: "160x160", type: "image/jpeg" }] : [],
    })
  }
}

/** Plays `track`; the queue continues with the tracks after it in `queue`. */
export function play(track: Asset, queue: Asset[] = [track]) {
  if (current.value?.id === track.id && !player.failed) return toggle()
  player.queue = queue.slice()
  player.index = Math.max(0, player.queue.findIndex(item => item.id === track.id))
  load()
}

/** Plays `track` from `seconds`, such as a line of its lyrics. */
export function playFrom(track: Asset, seconds: number) {
  if (current.value?.id === track.id && !player.failed) {
    seek(seconds)
    if (!player.playing) toggle()
    return
  }
  player.queue = [track]
  player.index = 0
  load(seconds)
}

export function toggle() {
  const media = element()
  if (media.paused) void media.play().catch(() => { player.playing = false })
  else media.pause()
}

export function next() {
  if (player.index >= player.queue.length - 1) return
  player.index += 1
  load()
}

/** Restarts the track after its first seconds, as players do; goes back one track before. */
export function previous() {
  if (player.time > 3 || player.index === 0) return seek(0)
  player.index -= 1
  load()
}

export function seek(seconds: number) {
  const media = element()
  media.currentTime = seconds
  player.time = seconds
}

export function stop() {
  audio?.pause()
  audio?.removeAttribute("src")
  audio?.load()
  player.queue = []
  player.index = -1
  if ("mediaSession" in navigator) navigator.mediaSession.metadata = null
}
