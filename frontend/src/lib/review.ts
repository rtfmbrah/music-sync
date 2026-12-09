import { m } from "@/lib/i18n"
import type { Candidate, ReviewGroup, Source } from "@/lib/api"
import { sourceName, trackLength } from "@/lib/format"

/** Helpers shared by the Review page and its entries. */
export const pending = (group: ReviewGroup) => group.candidates.filter(candidate => candidate.status === "pending")
export const dismissed = (group: ReviewGroup) => group.candidates.filter(candidate => candidate.status === "dismissed")
export const approvedOf = (group: ReviewGroup) => group.candidates.find(candidate => candidate.status === "approved")

/** A deleted video keeps only a placeholder such as "[Deleted video]" as its title. */
export const knownTitle = (group: ReviewGroup) => !!group.title && !group.title.startsWith("[")
export const titleOf = (group: ReviewGroup) => knownTitle(group) ? group.title! : group.title ? m.deletedVideo : m.unknownTrack

export function playlistsOf(group: ReviewGroup, sources: Source[]) {
  const names = group.sources.map(id => sources.find(source => source.id === id)).filter(source => source != null).map(sourceName)
  return names.length ? m.inPlaylists(names.join(", ")) : ""
}

/** The artist and length, or for a deleted video the title listed before it. */
export function originalMeta(group: ReviewGroup) {
  if (!knownTitle(group) && group.after) return m.listedAfter(group.after)
  return [group.artist, group.duration_secs ? trackLength(group.duration_secs) : ""].filter(Boolean).join(", ")
}

/** The channel, the length and how it compares with the missing track. */
export function optionMeta(candidate: Candidate, group: ReviewGroup) {
  const parts = [candidate.artist ?? ""]
  if (candidate.duration_secs) {
    parts.push(trackLength(candidate.duration_secs))
    const original = group.duration_secs ?? candidate.original_duration_secs
    if (original) {
      const gap = Math.round(candidate.duration_secs - original)
      parts.push(Math.abs(gap) <= 2 ? m.sameLength : gap > 0 ? m.longerBy(gap) : m.shorterBy(-gap))
    }
  }
  return parts.filter(Boolean).join(", ")
}

export const sameAudio = (candidate: Candidate) => candidate.reason?.startsWith("Matching audio") ?? false
export const youtube = (id: string) => `https://www.youtube.com/watch?v=${encodeURIComponent(id)}`
