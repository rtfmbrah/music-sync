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

export function albumList(assets: Asset[]) {
  const releases = new Map<string, Asset[]>()
  for (const asset of assets) {
    const name = asset.album || m.noAlbum
    const group = releases.get(name)
    if (group)
      group.push(asset)
    else
      releases.set(name, [asset])
  }
  return [...releases].sort(([a], [b]) => a.localeCompare(b, locale))
}
