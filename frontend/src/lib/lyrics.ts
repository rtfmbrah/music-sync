import { reactive } from "vue"

/** One line of lyrics; `time` is set for synced (LRC) lyrics, in seconds. */
export interface LyricLine { time: number | null; text: string }

const STAMP = /^\[(\d{1,3}):(\d{1,2}(?:\.\d{1,3})?)\]/
// LRC header tags such as [ar:Artist] or [length:03:12] are not lines of the song.
const HEADER = /^\[[a-z#]+:[^\]]*\]$/i

/** The lyrics panel is opened from the player and from the tag editor for one track. */
export const lyricsPanel = reactive({ id: null as string | null, edit: false })

export function openLyrics(id: string, edit = false) {
  lyricsPanel.id = id
  lyricsPanel.edit = edit
}

export function closeLyrics() {
  lyricsPanel.id = null
}

/**
 * Splits lyrics into lines. Synced lyrics come back in time order, one line per time stamp;
 * a line without a stamp stays after the stamped line before it, so half-synced lyrics keep
 * every line while someone sets the times.
 */
export function parseLyrics(text: string | null | undefined): { synced: boolean, lines: LyricLine[] } {
  const lines: (LyricLine & { order: number })[] = []
  let previous = 0
  for (const raw of (text ?? "").replace(/\r\n?/g, "\n").split("\n")) {
    let line = raw.trim()
    if (HEADER.test(line) && !STAMP.test(line)) continue
    const times: number[] = []
    for (let match = STAMP.exec(line); match; match = STAMP.exec(line)) {
      times.push(Number(match[1]) * 60 + Number(match[2]))
      line = line.slice(match[0].length).trimStart()
    }
    if (times.length) {
      previous = Math.min(...times)
      lines.push(...times.map(time => ({ time, text: line, order: time })))
    } else {
      lines.push({ time: null, text: line, order: previous })
    }
  }
  const synced = lines.some(line => line.time != null)
  if (synced) {
    // A stable sort keeps unstamped lines after their stamped neighbour.
    const sorted = lines.map((line, index) => ({ line, index }))
      .sort((a, b) => a.line.order - b.line.order || a.index - b.index)
      .map(({ line }) => ({ time: line.time, text: line.text }))
    return { synced, lines: trimBlank(sorted) }
  }
  return { synced, lines: trimBlank(lines.map(({ time, text }) => ({ time, text }))) }
}

function trimBlank(lines: LyricLine[]) {
  const first = lines.findIndex(line => line.text || line.time != null)
  if (first < 0) return []
  let last = lines.length - 1
  while (last > first && !lines[last].text && lines[last].time == null) last -= 1
  return lines.slice(first, last + 1)
}

/** The index of the line being sung at `seconds`, or -1 before the first line. */
export function lineAt(lines: LyricLine[], seconds: number) {
  let found = -1
  lines.forEach((line, index) => {
    if (line.time != null && line.time <= seconds + 0.15) found = index
  })
  return found
}

/** "1:05" for the margin of the lyrics view. */
export function clockTime(seconds: number) {
  const whole = Math.max(0, Math.floor(seconds))
  return `${Math.floor(whole / 60)}:${String(whole % 60).padStart(2, "0")}`
}

/** "[01:05.32]", the LRC time stamp. */
export function stamp(seconds: number) {
  const hundredths = Math.max(0, Math.round(seconds * 100))
  const minutes = Math.floor(hundredths / 6000)
  const rest = (hundredths % 6000) / 100
  return `[${String(minutes).padStart(2, "0")}:${rest.toFixed(2).padStart(5, "0")}]`
}

/**
 * Puts the time stamp `seconds` in front of the line the caret is on, replacing any stamp it
 * had, and returns the new text with the caret at the start of the next line.
 */
export function stampLine(text: string, caret: number, seconds: number) {
  const start = text.lastIndexOf("\n", Math.max(0, caret - 1)) + 1
  const end = text.indexOf("\n", start)
  const lineEnd = end === -1 ? text.length : end
  let line = text.slice(start, lineEnd)
  while (STAMP.test(line.trimStart())) line = line.trimStart().replace(STAMP, "")
  const updated = `${stamp(seconds)}${line.trimStart()}`
  const next = text.slice(0, start) + updated + text.slice(lineEnd)
  const nextLine = end === -1 ? next.length : start + updated.length + 1
  return { text: next, caret: Math.min(nextLine, next.length) }
}

/** A short summary for the tag editor: "42 lines, synced". */
export function lyricsSummary(text: string | null | undefined) {
  const { synced, lines } = parseLyrics(text)
  return { lines: lines.filter(line => line.text).length, synced }
}
