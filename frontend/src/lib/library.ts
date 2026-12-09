import { locale, m } from "./i18n"
import type { Asset } from "./api"

export interface Folder {
  name: string
  folders: Folder[]
  assets: Asset[]
}

export function folderTree(assets: Asset[]): Folder {
  const root: Folder = { name: "", folders: [], assets: [] }
  const folders = new Map<string, Folder>([["", root]])
  for (const asset of assets) {
    const parts = asset.path.split("/").filter(Boolean).slice(0, -1)
    let path = ""
    let parent = root
    for (const part of parts) {
      path += `/${part}`
      let folder = folders.get(path)
      if (!folder) {
        folder = { name: part, folders: [], assets: [] }
        folders.set(path, folder)
        parent.folders.push(folder)
      }
      parent = folder
    }
    parent.assets.push(asset)
  }

  for (const folder of folders.values()) {
    folder.folders.sort((a, b) => a.name.localeCompare(b.name, locale))
    folder.assets.sort((a, b) => a.path.localeCompare(b.path, locale))
  }
  return root
}

export interface Album { name: string; assets: Asset[]; cover?: string | null }

export function albumList(assets: Asset[]): Album[] {
  const releases = new Map<string, Album>()
  for (const asset of assets) {
    const name = asset.album || m.noAlbum
    const album = releases.get(name)
    if (album) {
      album.assets.push(asset)
      album.cover ??= asset.cover_url
    } else {
      releases.set(name, { name, assets: [asset], cover: asset.cover_url })
    }
  }
  return [...releases.values()].sort((a, b) => collator.compare(a.name, b.name))
}

/** A track with the lowercase text of every field the search looks at, built once per status. */
export interface Searchable { asset: Asset; text: string }

export function searchIndex(assets: Asset[]): Searchable[] {
  return assets.map(asset => ({
    asset,
    text: [asset.title, asset.artist, asset.album, asset.path].filter(Boolean).join("\n").toLocaleLowerCase(locale),
  }))
}

/** Tracks whose fields contain every word of the query, in any field and any order. */
export function search(index: Searchable[], query: string): Asset[] {
  const words = query.toLocaleLowerCase(locale).split(/\s+/).filter(Boolean)
  if (!words.length) return index.map(entry => entry.asset)
  return index.filter(entry => words.every(word => entry.text.includes(word))).map(entry => entry.asset)
}

export const trackSorts = ["title", "artist", "album"] as const
export type TrackSort = (typeof trackSorts)[number]

/** One row of the track list: a letter heading or a track under it. */
export type TrackRow =
  | { kind: "letter"; letter: string; key: string }
  | { kind: "track"; asset: Asset; key: string }

const collator = new Intl.Collator(locale, { sensitivity: "base", numeric: true })

/** A to Z by the first letter without accents; anything else goes under "#", after Z. */
export function letterOf(text: string | null | undefined): string {
  const first = (text ?? "").trim().normalize("NFD").charAt(0).toLocaleUpperCase(locale)
  return first >= "A" && first <= "Z" ? first : "#"
}

/** Sorts tracks by one field and puts a letter heading before each group. */
export function trackRows(assets: Asset[], sort: TrackSort): TrackRow[] {
  const keyed = assets.map(asset => {
    const key = asset[sort] ?? ""
    return { asset, key, letter: letterOf(key) }
  })
  keyed.sort((a, b) => (a.letter === "#" ? 1 : 0) - (b.letter === "#" ? 1 : 0)
    || a.letter.localeCompare(b.letter)
    || collator.compare(a.key, b.key)
    || collator.compare(a.asset.title, b.asset.title))
  const rows: TrackRow[] = []
  let letter = ""
  for (const entry of keyed) {
    if (entry.letter !== letter) {
      letter = entry.letter
      rows.push({ kind: "letter", letter, key: `letter-${letter}` })
    }
    rows.push({ kind: "track", asset: entry.asset, key: entry.asset.id })
  }
  return rows
}
