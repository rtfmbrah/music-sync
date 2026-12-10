import type { PlaylistEntry } from "@/lib/api"

export type Change = "same" | "added" | "removed" | "moved"

/** One side of a row: the entry, its place in its own list, and how it changed. A moved
 * entry also knows its place in the other list. */
export interface Cell<T extends PlaylistEntry> {
  entry: T
  index: number
  change: Change
  partner?: number
}

/** A row of the comparison. Both sides share it so that they line up; a side may be empty.
 * A folded row stands for the unchanged rows whose keys it lists. `before` is the number of
 * shared entries above the row, which is where a track dropped on its upper edge goes. */
export interface DiffRow<T extends PlaylistEntry> {
  key: string
  left?: Cell<PlaylistEntry>
  right?: Cell<T>
  fold?: { keys: string[]; count: number }
  before: number
}

export interface Link { key: string; from: number; to: number }

export interface Comparison<T extends PlaylistEntry> {
  rows: DiffRow<T>[]
  links: Link[]
  changed: boolean
}

const CONTEXT = 2
const FOLD_AT = 4

/** Pairs each entry of the edited list with one of the original, by occurrence first and then,
 * for a track added back, by track. */
function pair(original: PlaylistEntry[], edited: PlaylistEntry[]) {
  const byId = new Map(original.map((entry, index) => [entry.id, index]))
  const toOriginal = edited.map(entry => byId.get(entry.id) ?? -1)
  const used = new Set(toOriginal.filter(index => index >= 0))
  const byTrack = new Map<string, number[]>()
  original.forEach((entry, index) => {
    if (!used.has(index)) byTrack.set(entry.track_id, [...byTrack.get(entry.track_id) ?? [], index])
  })
  toOriginal.forEach((index, position) => {
    if (index < 0) toOriginal[position] = byTrack.get(edited[position].track_id)?.shift() ?? -1
  })
  return toOriginal
}

/** The edited positions whose original positions rise the longest way: they kept their order.
 * Every other paired entry moved. Patience sorting, O(n log n), for lists of hundreds. */
function keptInOrder(toOriginal: number[]) {
  const tails: number[] = []
  const previous = new Array<number>(toOriginal.length).fill(-1)
  toOriginal.forEach((value, position) => {
    if (value < 0) return
    let low = 0
    let high = tails.length
    while (low < high) {
      const middle = (low + high) >> 1
      if (toOriginal[tails[middle]] < value) low = middle + 1
      else high = middle
    }
    if (low > 0) previous[position] = tails[low - 1]
    tails[low] = position
  })
  const kept = new Set<number>()
  for (let position = tails.at(-1) ?? -1; position >= 0; position = previous[position]) kept.add(position)
  return kept
}

/** Lines up the original and the edited playlist. Unchanged runs fold to their edges; with no
 * change at all the whole list folds to one row. Rows the owner opened stay open while the
 * changes around them move. */
export function compare<T extends PlaylistEntry>(original: PlaylistEntry[], edited: T[], opened: ReadonlySet<string>): Comparison<T> {
  const toOriginal = pair(original, edited)
  const kept = keptInOrder(toOriginal)
  const toEdited = new Array<number>(original.length).fill(-1)
  toOriginal.forEach((index, position) => { if (index >= 0) toEdited[index] = position })
  const keptOriginal = new Set([...kept].map(position => toOriginal[position]))

  const rows: DiffRow<T>[] = []
  let shared = 0
  const push = (row: Omit<DiffRow<T>, "before">) => {
    rows.push({ ...row, before: shared })
    if (row.right) shared += 1
  }
  const left = (index: number): Cell<PlaylistEntry> => toEdited[index] < 0
    ? { entry: original[index], index, change: "removed" }
    : { entry: original[index], index, change: "moved", partner: toEdited[index] }
  const right = (position: number): Cell<T> => toOriginal[position] < 0
    ? { entry: edited[position], index: position, change: "added" }
    : { entry: edited[position], index: position, change: "moved", partner: toOriginal[position] }
  let i = 0
  let j = 0
  while (i < original.length || j < edited.length) {
    const leftOpen = i < original.length && !keptOriginal.has(i)
    const rightOpen = j < edited.length && !kept.has(j)
    // A removed track keeps a row of its own, so that the single list on a phone can show it.
    if (leftOpen && toEdited[i] < 0) push({ key: `l:${original[i].id}`, left: left(i++) })
    else if (leftOpen && rightOpen) push({ key: `l:${original[i].id}`, left: left(i++), right: right(j++) })
    else if (leftOpen) push({ key: `l:${original[i].id}`, left: left(i++) })
    else if (rightOpen) push({ key: `r:${edited[j].id}`, right: right(j++) })
    else push({ key: `s:${edited[j].id}`, left: { entry: original[i], index: i++, change: "same" }, right: { entry: edited[j], index: j++, change: "same" } })
  }

  const changed = rows.some(row => row.left?.change !== "same")
  const folded = fold(rows, opened)
  const leftRow = new Map<number, number>()
  const rightRow = new Map<number, number>()
  folded.forEach((row, index) => {
    if (row.left?.change === "moved") leftRow.set(row.left.index, index)
    if (row.right?.change === "moved") rightRow.set(row.right.index, index)
  })
  const links = [...rightRow].map(([position, to]) => ({ key: edited[position].id, from: leftRow.get(toOriginal[position])!, to }))
  return { rows: folded, links, changed }
}

function fold<T extends PlaylistEntry>(rows: DiffRow<T>[], opened: ReadonlySet<string>) {
  const output: DiffRow<T>[] = []
  let start = 0
  while (start < rows.length) {
    if (rows[start].left?.change !== "same") {
      output.push(rows[start++])
      continue
    }
    let end = start
    while (end < rows.length && rows[end].left?.change === "same") end++
    const from = start + (start === 0 ? 0 : CONTEXT)
    const to = end - (end === rows.length ? 0 : CONTEXT)
    if (to - from < FOLD_AT) {
      output.push(...rows.slice(start, end))
      start = end
      continue
    }
    output.push(...rows.slice(start, from))
    for (let index = from; index < to;) {
      if (opened.has(rows[index].key)) {
        output.push(rows[index++])
        continue
      }
      let stop = index
      while (stop < to && !opened.has(rows[stop].key)) stop++
      const hidden = rows.slice(index, stop)
      if (hidden.length < FOLD_AT) output.push(...hidden)
      else output.push({ key: `f:${hidden[0].key}`, fold: { keys: hidden.map(row => row.key), count: hidden.length }, before: hidden[0].before })
      index = stop
    }
    output.push(...rows.slice(to, end))
    start = end
  }
  return output
}
