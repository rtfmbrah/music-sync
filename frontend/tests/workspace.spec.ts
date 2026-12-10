import { createRequire } from "node:module"
import { expect, test, type Page } from "@playwright/test"
import type { Asset, Candidate, Job, Metadata, Playlist, PlaylistEditEntry, Source, SourceInput } from "../src/lib/api"

const require = createRequire(import.meta.url)
const coverUrl = "/api/library/AAAAAAA0001/cover?v=1"
// A 1×1 PNG stands in for a track's cover preview.
const coverImage = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64")
// Two seconds of silent 8 kHz mono WAV stand in for a track's audio.
function silentWav(seconds = 2) {
  const samples = 8000 * seconds
  const wav = Buffer.alloc(44 + samples)
  wav.write("RIFF", 0); wav.writeUInt32LE(36 + samples, 4); wav.write("WAVEfmt ", 8)
  wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22)
  wav.writeUInt32LE(8000, 24); wav.writeUInt32LE(8000, 28); wav.writeUInt16LE(1, 32); wav.writeUInt16LE(8, 34)
  wav.write("data", 36); wav.writeUInt32LE(samples, 40); wav.fill(128, 44)
  return wav
}
const upstream = [
  { id: "source-a", track_id: "AAAAAAA0001", title: "Morning Cut", cover_url: coverUrl },
  { id: "source-b", track_id: "BBBBBBB0002", title: "Evening Edit" },
]

// Twelve tracks; the third is unavailable on YouTube and the fourth not downloaded yet.
const longList = Array.from({ length: 12 }, (_, index) => ({
  id: `long-${index + 1}`, track_id: `L${String(index + 1).padStart(10, "0")}`, title: `Track ${index + 1}`,
  missing: index === 2 ? "unavailable" as const : index === 3 ? "pending" as const : null,
}))

async function mockApi(page: Page, options: { long?: boolean; noCookies?: boolean; stale?: boolean; duplicates?: boolean; suspectCount?: number; history?: boolean; interval?: number; groupedCandidates?: boolean; local?: boolean; lyrics?: string; collage?: string[]; steps?: boolean; artist?: string; deleted?: boolean; cookiesRejected?: boolean } = {}) {
  let sources: Source[] = [{ id: 1, name: "Abendmix", kind: "playlist", url: "https://music.youtube.com/playlist?list=PLsynthetic" }]
  if (options.local) sources.push({ id: 7, name: "Road Trip", kind: "local", url: "/srv/music/_playlists/Road Trip.m3u", tracks: 2, missing: 0 })
  let libraryPath = "/srv/music-sync/library"
  let jobs: Job[] = options.history ? [{ id: 3, status: "complete" }] : []
  if (options.steps) jobs = [{
    id: 5, kind: "sync", source_id: null, status: "complete", message: "Sync complete",
    started_at: "2026-12-09T15:21:46Z", completed_at: "2026-12-09T15:25:09Z",
    steps: [
      { kind: "source", source_id: 1, outcome: "done", summary: "2 new tracks", started_at: "2026-12-09T15:21:46Z", finished_at: "2026-12-09T15:22:15Z" },
      { kind: "releases", outcome: "done", summary: "0 track(s) moved to their album, 14 genre(s) added", started_at: "2026-12-09T15:22:15Z", finished_at: "2026-12-09T15:22:40Z" },
      { kind: "lyrics", outcome: "waiting", summary: "Found for 46 of 100 track(s); LRCLIB asked to wait", started_at: "2026-12-09T15:22:41Z", finished_at: "2026-12-09T15:25:08Z" },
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
        cookies_configured: cookiesConfigured, navidrome_configured: false, sync_interval_seconds: 21_600,
        cookies_rejected_at: options.cookiesRejected ? "2026-12-09T19:00:00+00:00" : null,
        log_file: "/state/music-sync/sync.log",
      } } })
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

test("manages a source and displays real sync progress", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/sources")
  await expect(page.getByRole("link", { name: "Abendmix", exact: true })).toBeVisible()
  await page.getByRole("button", { name: "Add source" }).click()
  const dialog = page.getByRole("dialog")
  await dialog.getByLabel("YouTube URL").fill("https://example.test/playlist?list=PLsynthetic")
  await dialog.getByRole("button", { name: "Add source" }).click()
  await expect(dialog.getByText("Enter a valid YouTube HTTPS URL.")).toBeVisible()
  // The link says what kind of source it is.
  await dialog.getByLabel("YouTube URL").fill("https://music.youtube.com/playlist?list=PLsynthetic2")
  await expect(dialog.getByText("A playlist", { exact: true })).toBeVisible()
  await expect(dialog.getByRole("checkbox")).toHaveCount(0)
  await dialog.getByLabel("YouTube URL").fill("https://youtu.be/CCCCCCC0003")
  await expect(dialog.getByText("A single track", { exact: true })).toBeVisible()
  await dialog.getByLabel("Name (optional)").fill("Night Version")
  await dialog.getByRole("button", { name: "Add source" }).click()
  await expect(page.getByText("Night Version", { exact: true })).toBeVisible()

  // A source is edited on its own page.
  await page.getByRole("link", { name: "Night Version", exact: true }).click()
  await expect(page.getByRole("button", { name: /^Tracks/ })).toHaveCount(0)
  await expect(page.getByText("A single track", { exact: true })).toBeVisible()
  const scheduled = page.getByRole("checkbox", { name: "Include in automatic sync" })
  await expect(scheduled).toBeChecked()
  await page.getByLabel("Name (optional)").fill("Night Mix")
  await scheduled.uncheck()
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect(page.getByRole("heading", { name: "Night Mix" })).toBeVisible()
  expect(writes).toContainEqual({ source: 2, url: "https://youtu.be/CCCCCCC0003", name: "Night Mix", manual_only: true })
  await page.getByRole("link", { name: "Sources" }).first().click()
  await page.getByRole("button", { name: "Sync Night Mix" }).click()
  await page.getByRole("link", { name: "View activity" }).click()
  await expect(page.getByRole("progressbar", { name: "Progress" })).toBeVisible()
  await expect(page.getByText("1 / 3")).toBeVisible()
  expect(writes).toContainEqual({ source_id: 2 })

  await page.getByRole("navigation").getByRole("link", { name: "Sources" }).click()
  await expect(page.getByRole("button", { name: /More actions/ })).toHaveCount(0)
  await page.getByRole("link", { name: "Night Mix", exact: true }).click()
  await page.getByRole("button", { name: "Remove source" }).click()
  await page.getByRole("alertdialog").getByRole("button", { name: "Remove source" }).click()
  await expect(page).toHaveURL(/#\/sources$/)
  await expect(page.getByText("Night Mix", { exact: true })).toHaveCount(0)
})

test("edits one effective playlist while preserving the original in the UI", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/sources/1")
  await expect(page.getByRole("heading", { name: "Abendmix" })).toBeVisible()
  // The lists stay folded until asked for.
  await expect(page.getByTestId("effective-tracks")).toHaveCount(0)
  await openTracks(page)
  const effective = page.getByTestId("effective-tracks")
  await effective.getByRole("button", { name: "Move Evening Edit up" }).click()
  await effective.getByRole("button", { name: "Remove Morning Cut" }).click()
  await page.getByLabel("YouTube track").fill("https://youtu.be/CCCCCCC0003")
  await page.locator("form").filter({ has: page.getByLabel("YouTube track") }).getByRole("button", { name: "Add" }).click()
  await page.getByRole("button", { name: "Save playlist" }).click()
  await expect(page.getByText("Local changes saved", { exact: true })).toBeVisible()
  expect(writes).toContainEqual({ revision: "before", entries: [{ id: "source-b", track_id: "BBBBBBB0002" }, { track_id: "CCCCCCC0003" }] })
  await expect(page.getByRole("region", { name: "YouTube original" }).getByText("Morning Cut")).toBeVisible()

  await page.getByRole("button", { name: "Reset local changes" }).click()
  await page.getByRole("alertdialog").getByRole("button", { name: "Reset" }).click()
  await expect(effective.getByText("Morning Cut")).toBeVisible()
  await expect(effective.getByText("CCCCCCC0003")).toHaveCount(0)
})

test("puts page actions in the thumb zone on a phone", async ({ page }) => {
  await mockApi(page)
  await page.setViewportSize({ width: 390, height: 844 })
  for (const [path, action] of [["/#/sources", "Sync all"]]) {
    await page.goto(path)
    const button = page.getByRole("button", { name: action })
    const box = (await button.boundingBox())!
    const nav = (await page.getByRole("navigation").boundingBox())!
    expect(box.y, `${action} sits in the lower quarter`).toBeGreaterThan(844 * 0.75)
    expect(box.y + box.height).toBeLessThanOrEqual(nav.y)
    expect(box.height).toBeGreaterThanOrEqual(44)
  }
  // The last tile stays reachable above the action bar.
  await page.goto("/#/sources")
  await page.getByRole("link", { name: "Abendmix", exact: true }).scrollIntoViewIfNeeded()
  const bar = (await page.getByRole("button", { name: "Sync all" }).boundingBox())!
  const title = (await page.getByRole("link", { name: "Abendmix", exact: true }).boundingBox())!
  expect(title.y + title.height).toBeLessThan(bar.y)
})

test("aligns original and shared playlist rows at one height", async ({ page }) => {
  await mockApi(page, { long: true })
  await page.goto("/#/sources/1")
  await openTracks(page)
  const original = page.getByRole("region", { name: "YouTube original" }).locator(".track-list > li")
  const effective = page.getByTestId("effective-tracks").locator(":scope > li:not(.drop-line)")
  await expect(original.first()).toBeVisible()
  await page.getByTestId("effective-tracks").getByRole("button", { name: "Move Track 6 up" }).click()
  await page.getByTestId("effective-tracks").getByRole("button", { name: "Remove Track 2" }).click()
  // Every row of the original sits at the same height as its partner, gaps included.
  const tops = async (rows: typeof original) => rows.evaluateAll(items => items.map(item => {
    const box = item.getBoundingClientRect()
    return `${Math.round(box.top)}:${Math.round(box.height)}`
  }))
  expect(await tops(original)).toEqual(await tops(effective))

  // A phone shows the shared playlist alone, at one row height.
  await page.setViewportSize({ width: 390, height: 900 })
  await expect(page.getByRole("region", { name: "YouTube original" })).toHaveCount(0)
  const heights = await page.getByTestId("effective-tracks").locator(".track-row").evaluateAll(items =>
    items.map(item => Math.round(item.getBoundingClientRect().height)))
  expect(new Set(heights).size, `row heights: ${heights.join(", ")}`).toBe(1)
})

test("compares the playlists with lines for moved tracks and folds what did not change", async ({ page }) => {
  const writes = await mockApi(page, { long: true })
  await page.setViewportSize({ width: 1440, height: 1000 })
  await page.goto("/#/sources/1")
  await openTracks(page, false)
  const shared = page.getByTestId("effective-tracks")
  const row = (title: string) => shared.locator(".track-row").filter({ has: page.getByTitle(title, { exact: true }) })
  // Nothing changed yet: the whole list folds to one row, and opening it shows every track.
  await expect(shared.locator(".track-row")).toHaveCount(0)
  await shared.getByRole("button", { name: "Show 12 unchanged tracks" }).click()
  await expect(shared.locator(".track-row")).toHaveCount(12)
  await expect(page.locator(".diff-line")).toHaveCount(0)
  await expect(row("Track 3").getByText("Unavailable")).toBeVisible()
  await expect(row("Track 4").getByText("Not downloaded")).toBeVisible()

  // Drag Track 10 by its number to the top.
  const grip = (await row("Track 10").locator(".track-grip").boundingBox())!
  const first = (await row("Track 1").boundingBox())!
  await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2)
  await page.mouse.down()
  await page.mouse.move(grip.x + grip.width / 2, first.y + 4, { steps: 8 })
  await expect(page.locator(".drop-line")).toBeVisible()
  await page.mouse.up()
  await expect(page.locator(".drop-line")).toHaveCount(0)
  await expect(shared.locator(".track-row").first()).toContainText("Track 10")
  await expect(row("Track 10").getByText("From 10")).toBeVisible()
  await expect(page.locator(".diff-line")).toHaveCount(1)
  // Both ends of the line widen into the rows they join.
  await expect(page.locator(".diff-flare")).toHaveCount(2)
  // Rows the owner opened stay open while the changes around them move.
  await expect(row("Track 5")).toBeVisible()
  await expect(shared.getByRole("button", { name: /^Show \d+ unchanged/ })).toHaveCount(0)

  // Escape puts a dragged row back.
  const second = (await row("Track 2").locator(".track-grip").boundingBox())!
  await page.mouse.move(second.x + 4, second.y + 4)
  await page.mouse.down()
  await page.mouse.move(second.x + 4, second.y + 200, { steps: 5 })
  await page.keyboard.press("Escape")
  await page.mouse.up()
  await expect(shared.locator(".track-row").nth(2)).toContainText("Track 2")

  // A removed track stays in the original, marked, and comes back where it stood.
  await shared.getByRole("button", { name: "Remove Track 2" }).click()
  const original = page.getByRole("region", { name: "YouTube original" })
  await expect(original.locator('.track-row[data-change="removed"]')).toContainText("Track 2")
  await original.getByRole("button", { name: "Restore Track 2" }).click()
  await expect(original.locator('.track-row[data-change="removed"]')).toHaveCount(0)

  await shared.getByRole("button", { name: "Remove Track 12" }).click()
  await page.getByRole("button", { name: "Save playlist" }).click()
  await expect(page.getByText("Local changes saved", { exact: true })).toBeVisible()
  expect(writes.at(-1)).toEqual({ revision: "before", entries: [10, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11].map(n => ({ id: `long-${n}`, track_id: longList[n - 1].track_id })) })
  // The saved playlist folds Tracks 3 to 7 away between the edges of its changes.
  const fold = shared.getByRole("button", { name: "Show 5 unchanged tracks" })
  await expect(fold).toBeVisible()
  await expect(row("Track 5")).toHaveCount(0)
  await fold.click()
  await expect(row("Track 5")).toBeVisible()

  // On a phone the removed track shows in place in the one list.
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(shared.locator('.track-row[data-change="removed"]')).toContainText("Track 12")
  await expect(shared.getByRole("button", { name: "Restore Track 12" })).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
})

test("shows track and album covers, with a glyph where a track has none", async ({ page }) => {
  await mockApi(page)
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Albums" }).click()
  const album = page.locator("details.album").first()
  await expect(album.locator("summary .cover-art img")).toHaveJSProperty("complete", true)
  // A library with one album shows it open.
  await expect(album).toHaveAttribute("open", "")
  const row = album.locator(".asset-row").first()
  await expect(row.locator(".cover-art img")).toHaveAttribute("src", coverUrl)
  expect(await row.locator(".cover-art img").evaluate(image => (image as HTMLImageElement).naturalWidth)).toBe(1)

  await page.goto("/#/sources/1")
  await openTracks(page)
  // A playlist that matches YouTube shows as one list.
  await expect(page.getByRole("region", { name: "YouTube original" })).toHaveCount(0)
  const rows = page.getByTestId("effective-tracks").locator(".track-row")
  await expect(rows.nth(0).locator(".cover-art img")).toHaveAttribute("src", coverUrl)
  await expect(rows.nth(1).locator(".cover-art img")).toHaveCount(0)
  await expect(rows.nth(1).locator(".cover-art svg")).toBeVisible()
})

test("shows four track covers until the owner chooses an image or the YouTube cover", async ({ page }) => {
  const collage = [1, 2, 3, 4].map(version => `/api/library/AAAAAAA0001/cover?v=${version}`)
  const writes = await mockApi(page, { collage })
  await page.goto("/#/sources")
  await expect(page.locator(".source-tile-cover .cover-art[data-collage] img")).toHaveCount(4)

  await page.goto("/#/sources/1")
  const cover = page.getByRole("button", { name: "Change cover" })
  await expect(cover.locator(".cover-art[data-collage] img")).toHaveCount(4)
  const menu = page.getByRole("menu")
  await cover.click()
  await expect(menu.getByRole("menuitem")).toHaveText(["Choose image", "Use the YouTube cover"])
  const chooser = page.waitForEvent("filechooser")
  await menu.getByRole("menuitem", { name: "Choose image" }).click()
  await (await chooser).setFiles({ name: "notes.txt", mimeType: "text/plain", buffer: Buffer.from("text") })
  await expect(page.getByText("Choose a JPEG, PNG or WebP image")).toBeVisible()
  await page.locator('.source-cover input[type="file"]').setInputFiles({ name: "cover.png", mimeType: "image/png", buffer: coverImage })
  await expect(page.getByText("Cover saved")).toBeVisible()
  await expect(cover.locator(".cover-art img")).toHaveAttribute("src", "/api/sources/1/cover?v=2")
  expect(writes).toContainEqual({ sourceCover: "image/png" })

  await cover.click()
  await menu.getByRole("menuitem", { name: "Use the YouTube cover" }).click()
  await expect(page.getByText("Showing the YouTube cover")).toBeVisible()
  await expect(cover.locator(".cover-art img")).toHaveAttribute("src", "/api/sources/1/cover?v=3")
  // The menu works from the keyboard too.
  await expect(menu).toBeHidden()
  await cover.focus()
  await page.keyboard.press("Enter")
  await expect(menu.getByRole("menuitem")).toHaveText(["Choose image", "Show the first four tracks"])
  await expect(menu.getByRole("menuitem", { name: "Choose image" })).toBeFocused()
  await page.keyboard.press("ArrowDown")
  await page.keyboard.press("Enter")
  await expect(page.getByText("Showing the first four tracks")).toBeVisible()
  await expect(cover.locator(".cover-art[data-collage] img")).toHaveCount(4)
  expect(writes).toEqual(expect.arrayContaining(["youtube-cover", "reset-cover"]))

  await page.goto("/#/library")
  await page.getByRole("button", { name: "Edit metadata for Morning Cut" }).click()
  const dialog = page.getByRole("dialog")
  await dialog.locator('input[type="file"]').setInputFiles({ name: "cover.jpg", mimeType: "image/jpeg", buffer: Buffer.alloc(2048, 1) })
  await expect(dialog.getByRole("button", { name: "Choose image" })).toBeEnabled()
  await expect(page.getByText("Cover saved").last()).toBeVisible()
  await expect(dialog.locator(".cover-field img")).toHaveAttribute("src", /\/api\/library\/AAAAAAA0001\/cover\?v=\d+/)
  expect(writes).toContainEqual({ trackCover: "image/jpeg", size: 2048 })
})

test("plays a library track from its cover and keeps playing across pages", async ({ page }) => {
  await mockApi(page)
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Play Morning Cut" }).click()
  const player = page.getByRole("region", { name: "Player" })
  await expect(player.getByText("Morning Cut")).toBeVisible()
  await expect(player.getByRole("button", { name: "Pause" })).toBeVisible()
  await expect(page.getByRole("button", { name: "Pause Morning Cut" })).toHaveAttribute("aria-pressed", "true")
  await page.getByRole("navigation").getByRole("link", { name: "Sources" }).click()
  await expect(player).toBeVisible()
  await player.getByRole("button", { name: "Pause" }).click()
  await expect(player.getByRole("button", { name: "Play", exact: true })).toBeVisible()
  await expect(player.getByRole("slider", { name: "Position" })).toBeEnabled()
  await player.getByRole("button", { name: "Close player" }).click()
  await expect(player).toHaveCount(0)
})

test("keeps the chosen volume and mute state for the next visit", async ({ page }) => {
  await mockApi(page)
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Play Morning Cut" }).click()
  const player = page.getByRole("region", { name: "Player" })
  const volume = player.getByRole("slider", { name: "Volume" })
  await expect(volume).toHaveValue("100")
  await volume.fill("40")
  await player.getByRole("button", { name: "Mute" }).click()
  await expect(volume).toHaveValue("0")

  await page.reload()
  await page.getByRole("button", { name: "Play Morning Cut" }).click()
  await expect(volume).toHaveValue("0")
  await player.getByRole("button", { name: "Unmute" }).click()
  await expect(volume).toHaveValue("40")
  expect(await page.evaluate(() => JSON.parse(localStorage.getItem("music-sync.volume") ?? "null")))
    .toEqual({ volume: 0.4, muted: false })
  await expect(player.getByText("40%")).toBeVisible()

  // The wheel over the player changes the volume: 5 % a step, 1 % with Shift.
  await player.hover()
  await page.mouse.wheel(0, 100)
  await expect(volume).toHaveValue("35")
  await page.keyboard.down("Shift")
  await page.mouse.wheel(0, -100)
  await page.keyboard.up("Shift")
  await expect(volume).toHaveValue("36")
  await expect(player.getByText("36%")).toBeVisible()
})

const syncedLyrics = "[ar:Example Artist]\n[00:00.00]First line\n[00:01.00]Second line\n[00:01.50]Third line"

test("shows synced lyrics that follow the song and play from a line", async ({ page }) => {
  await mockApi(page, { lyrics: syncedLyrics })
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Play Morning Cut" }).click()
  await page.getByRole("region", { name: "Player" }).getByRole("button", { name: "Show lyrics" }).click()
  const sheet = page.getByRole("dialog", { name: "Morning Cut" })
  await expect(sheet.getByText("Example Artist", { exact: true })).toBeVisible()
  await expect(sheet.getByText("ar:Example")).toHaveCount(0)
  const third = sheet.getByRole("button", { name: /Third line/ })
  await third.click()
  await expect(third).toHaveAttribute("aria-current", "true")
  await expect(sheet.getByRole("button", { name: /First line/ })).not.toHaveAttribute("aria-current", "true")
  await page.keyboard.press("Escape")
  await expect(sheet).toHaveCount(0)
})

test("writes lyrics in their own panel and stamps the playing time on a line", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Edit metadata for Morning Cut" }).click()
  const dialog = page.getByRole("dialog", { name: "Edit metadata" })
  await expect(dialog.getByText("No lyrics yet")).toBeVisible()
  await dialog.getByLabel("Genre").fill("Rock")
  await expect(dialog.getByRole("button", { name: "Write lyrics" })).toBeDisabled()
  await expect(dialog.getByText("Save the tag changes first.")).toBeVisible()
  await dialog.getByLabel("Genre").fill("")
  await dialog.getByRole("button", { name: "Write lyrics" }).click()

  const sheet = page.getByRole("dialog", { name: "Morning Cut" })
  const editor = sheet.getByLabel("Lyrics", { exact: true })
  await expect(editor).toBeFocused()
  await expect(sheet.getByRole("button", { name: "Set time" })).toBeDisabled()
  await editor.fill("First line\nSecond line")
  // Closing with changes asks first.
  await page.keyboard.press("Escape")
  await sheet.getByRole("button", { name: "Keep editing" }).click()
  await sheet.getByRole("button", { name: "Play", exact: true }).click()
  await expect(sheet.getByRole("button", { name: "Pause", exact: true })).toBeVisible()
  await editor.evaluate((area: HTMLTextAreaElement) => area.setSelectionRange(0, 0))
  await sheet.getByRole("button", { name: "Set time" }).click()
  await expect(editor).toHaveValue(/^\[00:0\d\.\d\d\]First line\nSecond line$/)
  expect(await editor.evaluate((area: HTMLTextAreaElement) => area.selectionStart)).toBe((await editor.inputValue()).indexOf("Second"))
  await sheet.getByRole("button", { name: "Save lyrics" }).click()
  await expect(page.getByText("Lyrics saved")).toBeVisible()
  expect(writes.at(-1)).toMatchObject({ lyrics: expect.stringMatching(/^\[00:0\d\.\d\d\]First line\nSecond line$/) })
  await expect(sheet.getByRole("button", { name: /First line/ })).toBeVisible()
  await expect(sheet.getByText("Second line")).toBeVisible()
})

test("opens a lyrics file from the computer and rejects one that is not text", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Play Morning Cut" }).click()
  await page.getByRole("region", { name: "Player" }).getByRole("button", { name: "Show lyrics" }).click()
  const sheet = page.getByRole("dialog", { name: "Morning Cut" })
  const chooser = page.waitForEvent("filechooser")
  await sheet.getByRole("button", { name: "Open file" }).click()
  await (await chooser).setFiles({ name: "binary.lrc", mimeType: "application/octet-stream", buffer: Buffer.from([0, 1, 2, 3]) })
  await expect(sheet.getByText("This file is not a text file.")).toBeVisible()
  await sheet.locator('input[type="file"]').setInputFiles({
    name: "Morning Cut.lrc", mimeType: "text/plain",
    buffer: Buffer.from("\uFEFF[00:00.50]From the file\r\n[00:02.00]Second line\r\n"),
  })
  const editor = sheet.getByLabel("Lyrics", { exact: true })
  await expect(editor).toHaveValue("[00:00.50]From the file\n[00:02.00]Second line")
  await sheet.getByRole("button", { name: "Save lyrics" }).click()
  expect(writes.at(-1)).toMatchObject({ lyrics: "[00:00.50]From the file\n[00:02.00]Second line" })
  await expect(sheet.getByRole("button", { name: /From the file/ })).toBeVisible()
})

test("keeps exact duplicate occurrences and preserves a draft on revision conflict", async ({ page }) => {
  const writes = await mockApi(page, { stale: true, duplicates: true })
  await page.goto("/#/sources/1")
  await openTracks(page)
  const effective = page.getByTestId("effective-tracks")
  await effective.getByRole("button", { name: "Remove Morning Cut" }).first().click()
  const save = page.getByRole("button", { name: "Save playlist" })
  await save.click()
  await expect(page.getByText(/Your draft stays/)).toBeVisible()
  await expect(effective.getByText("Morning Cut", { exact: true })).toHaveCount(1)
  await expect(save).toBeDisabled()
  expect(writes).toContainEqual({ revision: "before", entries: [
    { id: "source-b", track_id: "BBBBBBB0002" }, { id: "source-a-repeat", track_id: "AAAAAAA0001" },
  ] })

  await page.getByRole("button", { name: "Refresh playlist" }).click()
  await page.getByRole("alertdialog").getByRole("button", { name: "Discard draft and reload" }).click()
  await expect(effective.getByText("Morning Cut", { exact: true })).toHaveCount(2)
})

test("requires confirmation before accepting an unusual YouTube snapshot", async ({ page }) => {
  const writes = await mockApi(page, { suspectCount: 0 })
  await page.goto("/#/sources/1")
  await expect(page.getByText("YouTube reports 0 tracks.", { exact: false })).toBeVisible()
  await page.getByRole("button", { name: "Confirm YouTube snapshot" }).click()
  await page.getByRole("alertdialog").getByRole("button", { name: "Confirm state" }).click()
  await expect(page.getByText("YouTube snapshot confirmed")).toBeVisible()
  expect(writes).toContain("accepted-snapshot")
})

test("updates only the changed metadata and reviews a replacement", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Edit metadata for Morning Cut" }).click()
  await page.getByRole("dialog").getByLabel("Title", { exact: true }).fill("Corrected title")
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect(page.getByText("Corrected title")).toBeVisible()
  expect(writes).toContainEqual({ title: "Corrected title" })

  await page.getByRole("navigation").getByRole("link", { name: /Review/ }).click()
  await page.getByRole("button", { name: "Use Night Version as the replacement" }).click()
  await expect(page.getByText("Replaced by Night Version")).toBeVisible()
  await page.getByRole("navigation").getByRole("link", { name: "Settings" }).click()
  await expect(page.getByRole("region", { name: "YouTube cookies" }).getByRole("button", { name: "Replace cookies" })).toBeVisible()
  await expect(page.getByRole("region", { name: "Sync log" }).getByText("/state/music-sync/sync.log")).toBeVisible()
  await expect(page.getByRole("button", { name: "Copy log path" })).toBeVisible()
  await expect(page.getByText("Configured sync interval")).toHaveCount(0)
  await expect(page.getByRole("region", { name: "Connections" }).getByText("Navidrome")).toBeVisible()
})

test("keeps controls accessible and the document within a narrow viewport", async ({ page }) => {
  await mockApi(page)
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto("/#/sources")
  await expect(page.getByRole("link", { name: "Abendmix", exact: true })).toBeVisible()
  await expect(page.locator("html")).toHaveAttribute("lang", "en-GB")
  await page.keyboard.press("Tab")
  await expect(page.getByText("Skip to content")).toBeFocused()
  await page.keyboard.press("Enter")
  await expect(page.getByRole("main")).toBeFocused()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
  await page.addScriptTag({ path: require.resolve("axe-core") })
  const violations = await page.evaluate(async () => {
    const axe = (window as typeof window & { axe: typeof import("axe-core") }).axe
    const results = await axe.run({ runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] } })
    return results.violations.map(violation => ({ id: violation.id, nodes: violation.nodes.map(node => node.target) }))
  })
  expect(violations).toEqual([])
})


test("follows sync logs, pauses, and recovers from stale responses", async ({ page }) => {
  await mockApi(page)
  let entries: string[] = []
  let failing = false
  let requests = 0
  await page.route("**/api/logs/sync", async route => {
    requests++
    if (failing) return route.fulfill({ status: 503 })
    return route.fulfill({ json: { lines: entries } })
  })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto("/#/settings")
  const output = page.getByRole("region", { name: "Recent sync log entries" })
  await expect(output.getByText("No log entries yet")).toBeVisible()
  entries = ["First synthetic entry", "<b>Plain text</b>"]
  await expect(output.getByText("First synthetic entry", { exact: false })).toBeVisible({ timeout: 10000 })
  await expect(output.locator("b")).toHaveCount(0)
  await page.getByRole("button", { name: "Pause updates" }).click()
  const pausedRequests = requests
  entries = ["A newer entry"]
  await page.waitForTimeout(2300)
  expect(requests).toBe(pausedRequests)
  await expect(output.getByText("First synthetic entry", { exact: false })).toBeVisible()
  await page.getByRole("button", { name: "Resume updates" }).click()
  await expect(output.getByText("A newer entry")).toBeVisible()
  failing = true
  await expect(page.getByText(/could not be updated/)).toBeVisible({ timeout: 10000 })
  await expect(output.getByText("A newer entry")).toBeVisible()
  failing = false
  entries = ["Recovered entry"]
  await page.getByRole("button", { name: "Try again" }).click()
  await expect(output).toBeFocused()
  await expect(output.getByText("Recovered entry")).toBeVisible()
  await expect(page.getByText("Live updates")).toBeVisible()
  await output.focus()
  await expect(output).toBeFocused()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)
  await page.getByRole("navigation").getByRole("link", { name: "Sources" }).click()
  const afterLeaving = requests
  await page.waitForTimeout(2300)
  expect(requests).toBe(afterLeaving)
})


test("saves and validates automatic sync settings", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/settings")
  await page.getByLabel("Enable automatic sync").check()
  await page.getByLabel("Sync every").fill("31")
  await chooseUnit(page, "Days")
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect(page.getByLabel("Sync every")).toHaveAccessibleDescription(/between 1 minute and 30 days/)
  await page.getByLabel("Sync every").fill("2")
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect(page.getByText(/Next run:/)).toBeVisible()
  expect(writes).toContainEqual({ enabled: true, interval_seconds: 172800, cron: null })

  // A cron expression replaces the interval; one the server cannot read is marked at the field.
  await page.getByRole("button", { name: "Cron", exact: true }).click()
  const cron = page.getByLabel("Cron expression")
  await cron.fill("0 3 * *")
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect(cron).toHaveAccessibleDescription(/Enter five cron fields/)
  await cron.fill("0 3 * * 1-5")
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 172800, cron: "0 3 * * 1-5" })
  await expect(cron).not.toHaveAttribute("aria-invalid", "true")
  await page.reload()
  await expect(page.getByLabel("Cron expression")).toHaveValue("0 3 * * 1-5")
  await page.getByRole("button", { name: "Interval", exact: true }).click()
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 172800, cron: null })
})

test("opens a finished job into its steps from start to end", async ({ page }) => {
  await mockApi(page, { steps: true })
  await page.goto("/#/jobs")
  const entry = page.locator("details.job-entry").first()
  const steps = entry.getByRole("list", { name: "Steps" })
  await expect(steps).toBeHidden()
  await entry.locator("summary").click()
  await expect(steps.getByRole("listitem")).toHaveText([
    /^Started/, /^Abendmix\s*2 new tracks/, /^Albums and genres\s*0 track\(s\) moved/, /^Lyrics\s*Found for 46 of 100 track\(s\); LRCLIB asked to wait/, /^Complete.*3 min 23 s$/,
  ])
  await expect(steps.getByRole("listitem").nth(3)).toHaveAttribute("data-state", "waiting")
  await entry.locator("summary").press("Enter")
  await expect(steps).toBeHidden()
})

test("lists what happened to each track and follows a running step until the owner scrolls back", async ({ page }) => {
  await mockApi(page)
  const note = (index: number, outcome = "done") => ({ track_id: `T${index}`, title: `Track ${index}`, artist: "Example Artist",
    outcome, detail: outcome === "running" ? "Downloading" : "Added to the library" })
  let count = 20
  const job = () => ({ id: 8, kind: "sync", status: "running", phase: "sync", message: `Abendmix: track ${count} of 400`, current: 0, total: 1,
    started_at: "2026-12-10T09:00:00Z", steps: [{ kind: "source", source_id: 1, outcome: "running", summary: "", started_at: "2026-12-10T09:00:00Z",
      tracks: [...Array.from({ length: count - 1 }, (_, index) => note(index + 1)), note(count, "running")] }] })
  await page.route("**/api/jobs", route => route.fulfill({ json: [job()] }))
  await page.goto("/#/jobs")
  const box = page.getByRole("list", { name: "20 tracks in this step" })
  await expect(box.getByRole("listitem").last()).toContainText("Track 20Example ArtistDownloading")
  const gap = () => page.locator(".track-notes").evaluate(element => element.scrollHeight - element.scrollTop - element.clientHeight)
  await expect.poll(gap).toBeLessThan(3)
  await expect(box).toHaveAttribute("data-more-above", "true")
  await expect(box).not.toHaveAttribute("data-more-below")

  count = 30
  await expect(page.getByRole("list", { name: "30 tracks in this step" })).toBeVisible({ timeout: 5000 })
  const notes = page.locator(".track-notes")
  await expect.poll(gap).toBeLessThan(3)

  // Once the owner scrolls back, new lines no longer move the box.
  await notes.evaluate(element => { element.scrollTop = 0 })
  await expect(notes).not.toHaveAttribute("data-more-above")
  count = 40
  await expect(page.getByRole("list", { name: "40 tracks in this step" })).toBeVisible({ timeout: 5000 })
  expect(await notes.evaluate(element => element.scrollTop)).toBe(0)
  await expect(notes).toHaveAttribute("data-more-below", "true")
})

test("keeps a long artist list on one line in the player", async ({ page }) => {
  const artist = Array.from({ length: 12 }, (_, index) => `Guest Artist ${index + 1}`).join(", ")
  await mockApi(page, { artist })
  for (const width of [1440, 1024, 390]) {
    await page.setViewportSize({ width, height: 800 })
    await page.goto("/#/library")
    await page.getByRole("button", { name: "Play Morning Cut" }).click()
    const meta = page.getByRole("region", { name: "Player" }).getByText(artist)
    await expect(meta).toHaveCSS("white-space", "nowrap")
    expect((await meta.boundingBox())!.height).toBeLessThan(24)
  }
})

test("warns when YouTube rejected the cookies and leads to replacing them", async ({ page }) => {
  await mockApi(page, { cookiesRejected: true })
  await page.goto("/#/sources")
  await expect(page.getByText("YouTube rejected the cookies.")).toBeVisible()
  await page.getByRole("link", { name: "Replace cookies" }).click()
  await expect(page).toHaveURL(/#\/settings#cookies$/)
  await expect(page.getByText(/Rejected by YouTube, 9 Dec 2026/)).toBeVisible()
  await expect(page.getByRole("heading", { name: "YouTube cookies" })).toBeInViewport()
})

test("confirms before clearing completed history", async ({ page }) => {
  const writes = await mockApi(page, { history: true })
  await page.goto("/#/jobs")
  await page.getByRole("button", { name: "Clear history" }).click()
  await expect(page.getByRole("alertdialog")).toContainText("Log files stay.")
  await page.getByRole("alertdialog").getByRole("button", { name: "Cancel" }).click()
  expect(writes).not.toContain("cleared-history")
  await page.locator("main").getByRole("button", { name: "Clear history" }).click()
  await page.getByRole("alertdialog").getByRole("button", { name: "Clear history" }).click()
  await expect(page.getByText("No syncs yet")).toBeVisible()
  await expect(page.getByRole("button", { name: "Refresh", exact: true })).toBeFocused()
  expect(writes).toContain("cleared-history")
})

test("keeps navigation in reach through route changes and resizing", async ({ page }) => {
  await mockApi(page)
  for (const width of [1280, 800, 390, 260]) {
    await page.setViewportSize({ width, height: 480 })
    for (const path of ["sources", "sources/1", "library", "jobs", "review", "settings"]) {
      await page.goto(`/#/${path}`)
      await page.locator("main").evaluate(el => { el.style.minHeight = "1400px" })
      await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight))
      const rail = await page.locator(".rail").boundingBox()
      const nav = await page.getByRole("navigation", { name: "Main navigation" }).boundingBox()
      expect(nav).not.toBeNull()
      if (width > 920) { expect(rail!.y).toBeCloseTo(0, 0); expect(rail!.height).toBe(480) }
      else { expect(nav!.y + nav!.height).toBeCloseTo(480, 0) }
      await expect(page.getByRole("navigation").getByRole("link", { name: "Settings" })).toBeInViewport()
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width)
    }
  }
  await page.getByRole("navigation").getByRole("link", { name: "Sources" }).focus()
  await page.keyboard.press("Enter")
  await expect(page.getByRole("heading", { name: "Sources", exact: true })).toBeVisible()
})


test("preserves a legacy second interval when only toggling the schedule", async ({ page }) => {
  const writes = await mockApi(page, { interval: 61 })
  await page.goto("/#/settings")
  await page.getByLabel("Enable automatic sync").check()
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect(page.getByText("Automatic sync saved")).toBeVisible()
  expect(writes).toContainEqual({ enabled: true, interval_seconds: 61, cron: null })
})

test("refreshes next run without replacing an edited schedule", async ({ page }) => {
  await page.clock.install()
  await mockApi(page)
  let reads = 0
  await page.route("**/api/settings/schedule", route => {
    reads++
    return route.fulfill({ json: { enabled: true, interval_seconds: 3600,
      next_run_at: reads === 1 ? "2026-12-08T12:00:00Z" : "2026-12-09T12:00:00Z" } })
  })
  await page.goto("/#/settings")
  await expect(page.getByLabel("Sync every")).toHaveValue("1")
  await page.getByLabel("Sync every").fill("3")
  const previous = await page.getByText(/Next run:/).textContent()
  await page.clock.fastForward(30_000)
  await expect.poll(() => reads).toBeGreaterThan(1)
  await expect(page.getByLabel("Sync every")).toHaveValue("3")
  await expect(page.getByText(/Next run:/)).not.toHaveText(previous!)
})


test("refreshes competing suggestions after approval", async ({ page }) => {
  await mockApi(page, { groupedCandidates: true })
  await page.goto("/#/review")
  await expect(page.getByRole("link", { name: /Review.*3 pending suggestions/ })).toBeVisible()
  // Each track with suggestions is a card with its original, a link to it, and the choices.
  const card = page.locator(".review-card").filter({ hasText: "Morning Cut" })
  await expect(card.getByText("Example Artist, 3:32")).toBeVisible()
  await expect(card.getByText("In Abendmix")).toBeVisible()
  await expect(card.getByRole("link", { name: "Open the original for Morning Cut on YouTube (new tab)" })).toBeVisible()
  await expect(card.getByText("Example Artist, 3:33, same length")).toBeVisible()
  await expect(card.getByText("Same audio as the original")).toBeVisible()
  await expect(card.getByText("4:20, 48 s longer")).toBeVisible()
  await expect(page.getByText("2 to decide")).toBeVisible()
  await card.getByRole("button", { name: "Use Night Version as the replacement" }).click()
  await expect(page.getByText("Replacement approved")).toBeVisible()
  await expect(page.getByRole("link", { name: /Review.*1 pending suggestion/ })).toBeVisible()
  await expect(page.getByText("1 to decide, 1 replaced")).toBeVisible()

  // A replaced track opens like an Activity job to change the choice or undo it.
  const entry = page.locator("details.review-entry").filter({ hasText: "Morning Cut" })
  await expect(entry.getByText("Replaced by Night Version")).toBeVisible()
  await entry.locator("summary").click()
  await expect(entry.getByText("Original: Example Artist, 3:32")).toBeVisible()
  await expect(entry.getByRole("link", { name: "Open the original for Morning Cut on YouTube (new tab)" })).toBeVisible()
  await expect(entry.getByRole("button", { name: "Use Other Version as the replacement" })).toBeVisible()
  await entry.getByRole("button", { name: "Stop using Night Version as the replacement" }).click()
  await expect(page.getByText("Replacement removed")).toBeVisible()

  // Without a replacement the track is still missing, under "No match yet" with its artist.
  await expect(page.getByText("1 to decide, 1 without a match")).toBeVisible()
  const missing = page.getByRole("region", { name: "No match yet" }).locator("details.review-entry")
  await expect(missing.getByText("Example Artist, 3:32")).toBeVisible()
  await missing.locator("summary").click()
  await expect(missing.getByText("No match found yet")).toBeVisible()
  await expect(missing.getByRole("button", { name: "Use Other Version as the replacement" })).toBeVisible()

  await page.getByRole("button", { name: "Dismiss every suggestion for Unknown track" }).click()
  await expect(page.getByText("Suggestions dismissed")).toBeVisible()
  await expect(page.getByRole("link", { name: /Review.*pending/ })).toHaveCount(0)
  await expect(page.getByText("2 without a match")).toBeVisible()
  await missing.getByRole("button", { name: "Search YouTube again for Morning Cut" }).click()
  await expect(page.getByText("Found 1 new suggestion")).toBeVisible()
  await expect(page.getByText("1 to decide, 1 without a match")).toBeVisible()
})

test("replaces a deleted video by hand and keeps suggestions on one line on a phone", async ({ page }) => {
  const writes = await mockApi(page, { groupedCandidates: true, deleted: true })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto("/#/review")
  await expect(page.getByText("2 to decide, 1 without a match")).toBeVisible()

  // Each suggestion keeps its title, link and button on one row; a long title is cut short.
  const option = page.locator(".review-option").filter({ hasText: "Night Version" })
  const title = await option.locator(".record-title").boundingBox()
  const use = await option.getByRole("button", { name: "Use Night Version as the replacement" }).boundingBox()
  expect(use!.x).toBeGreaterThan(title!.x + title!.width - 1)
  expect(use!.y).toBeLessThan(title!.y + 48)
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)

  // A deleted video has no title to search for or original to open.
  const entry = page.locator("details.review-entry").filter({ hasText: "Deleted video" })
  await expect(entry.getByText("Listed after Morning Cut")).toBeVisible()
  await entry.locator("summary").click()
  await expect(entry.getByText("No match found yet")).toHaveCount(0)
  await expect(entry.getByRole("link", { name: /Open the original/ })).toHaveCount(0)
  await expect(entry.getByRole("button", { name: /Search YouTube again/ })).toHaveCount(0)

  // The link field opens on request and closes again with Cancel or Escape.
  const open = entry.getByRole("button", { name: "Choose a replacement for Deleted video" })
  await open.click()
  const field = entry.getByLabel("YouTube link or video ID")
  await expect(field).toBeFocused()
  await entry.getByRole("button", { name: "Cancel" }).click()
  await expect(field).toHaveCount(0)
  await expect(open).toBeFocused()
  await open.click()
  await page.keyboard.press("Escape")
  await expect(field).toHaveCount(0)
  await open.click()

  await entry.getByRole("button", { name: "Use video" }).click()
  await expect(entry.getByText("Paste a YouTube link or video ID.")).toBeVisible()
  await field.fill("not a link")
  await entry.getByRole("button", { name: "Use video" }).click()
  await expect(entry.getByText("Invalid link or input.")).toBeVisible()
  await field.fill("https://music.youtube.com/watch?v=CHOSEN00001")
  await entry.getByRole("button", { name: "Use video" }).click()
  await expect(page.getByText("Replacement saved. It downloads with the next sync.")).toBeVisible()
  expect(writes).toContainEqual({ replacement: "DELETED0001", video: "https://music.youtube.com/watch?v=CHOSEN00001" })
  await expect(page.getByRole("region", { name: "Replaced" }).getByText("Replaced by Hand-picked Song")).toBeVisible()
})

test("replaces a missing track with a library track or an uploaded file", async ({ page }) => {
  const writes = await mockApi(page, { groupedCandidates: true, deleted: true })
  await page.goto("/#/review")
  const entry = page.locator("details.review-entry").filter({ hasText: "Deleted video" })
  await entry.locator("summary").click()
  await entry.getByRole("button", { name: "Choose a replacement for Deleted video" }).click()

  // The library search lists matching tracks; an unknown word finds none.
  await entry.getByRole("button", { name: "Library", exact: true }).click()
  const search = entry.getByLabel("Track in the library")
  await expect(search).toBeFocused()
  await search.fill("nothing like this")
  await expect(entry.getByText("No track in the library matches")).toBeVisible()
  await search.fill("morning")
  await entry.getByRole("button", { name: "Use Morning Cut as the replacement" }).click()
  await expect(page.getByText("Using Morning Cut")).toBeVisible()
  expect(writes).toContainEqual({ library: "DELETED0001", track: "AAAAAAA0001" })
})

test("uploads a file as the replacement and stays within a phone's width", async ({ page }) => {
  const writes = await mockApi(page, { groupedCandidates: true, deleted: true })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto("/#/review")
  const entry = page.locator("details.review-entry").filter({ hasText: "Deleted video" })
  await entry.locator("summary").click()
  await entry.getByRole("button", { name: "Choose a replacement for Deleted video" }).click()
  await entry.getByRole("button", { name: "File", exact: true }).click()
  await entry.getByRole("button", { name: "Upload" }).click()
  await expect(entry.getByText("Choose an audio file.")).toBeVisible()
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390)

  await entry.locator("input[type=file]").setInputFiles({ name: "SUPER EUROBEAT MIX.opus", mimeType: "audio/ogg", buffer: Buffer.alloc(4096, 1) })
  await expect(entry.getByText("SUPER EUROBEAT MIX.opus")).toBeVisible()
  await entry.getByRole("button", { name: "Upload" }).click()
  await expect(page.getByText("Using Uploaded Mix")).toBeVisible()
  expect(writes).toContainEqual({ upload: "DELETED0001", name: "SUPER EUROBEAT MIX.opus", size: 4096 })
  await expect(page.getByRole("region", { name: "Replaced" }).getByText("Replaced by Uploaded Mix")).toBeVisible()
})

test("ignores a stale schedule poll after saving and retains save errors", async ({ page }) => {
  await page.clock.install()
  await mockApi(page)
  let reads = 0
  let releasePoll: (() => void) | undefined
  await page.route("**/api/settings/schedule", async route => {
    if (route.request().method() === "PUT") return route.fulfill({ json: { enabled: true, interval_seconds: 7200, next_run_at: "2026-12-10T12:00:00Z" } })
    reads++
    if (reads === 2) await new Promise<void>(resolve => { releasePoll = resolve })
    return route.fulfill({ json: { enabled: false, interval_seconds: 3600, next_run_at: null } })
  })
  await page.goto("/#/settings")
  await expect(page.getByLabel("Sync every")).toHaveValue("1")
  await page.getByLabel("Sync every").fill("31")
  await chooseUnit(page, "Days")
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect(page.getByLabel("Sync every")).toHaveAccessibleDescription(/between 1 minute and 30 days/)
  await page.clock.fastForward(30_000)
  await expect.poll(() => reads).toBe(2)
  await page.getByLabel("Sync every").fill("2")
  await chooseUnit(page, "Hours")
  await page.getByLabel("Enable automatic sync").check()
  await page.getByRole("button", { name: "Save changes" }).click()
  await expect(page.getByText(/Next run:/)).toBeVisible()
  releasePoll!()
  await expect(page.getByLabel("Sync every")).toHaveValue("2")
  await expect(page.getByLabel("Enable automatic sync")).toBeChecked()
})

test("moves the library folder only after validation and confirmation", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/settings")
  const input = page.getByRole("textbox", { name: "Library folder" })
  await expect(input).toHaveValue("/srv/music-sync/library")
  const move = page.getByRole("main").getByRole("button", { name: "Move library" })
  await expect(move).toBeDisabled()
  await input.fill("/srv/music-sync/library/")
  await expect(move).toBeDisabled()
  await input.fill("music")
  await expect(page.getByText("Currently /srv/music-sync/library")).toBeVisible()
  await move.click()
  await expect(page.getByText("Enter an absolute path, for example /srv/music.")).toBeVisible()

  await input.fill("/srv/music")
  await move.click()
  const dialog = page.getByRole("alertdialog")
  await expect(dialog.getByText(/Moves 1 track to \/srv\/music/)).toBeVisible()
  await dialog.getByRole("button", { name: "Cancel" }).click()
  await expect(dialog).toBeHidden()
  expect(writes).toHaveLength(0)
  await move.click()
  await dialog.getByRole("button", { name: "Move library" }).click()
  expect(writes).toContainEqual({ path: "/srv/music" })
  await expect(page.getByText("Library move started")).toBeVisible()
  await expect(page.getByText("Currently /srv/music-sync/library")).toBeHidden()
  await expect(input).toHaveValue("/srv/music")
  await expect(move).toBeDisabled()
})

/** Opens the folded track lists of a source, and the list itself when nothing changed. */
async function openTracks(page: Page, unfold = true) {
  await page.getByRole("button", { name: /^Tracks/ }).click()
  await page.getByTestId("effective-tracks").waitFor()
  const fold = page.getByTestId("effective-tracks").getByRole("button", { name: /^Show \d+ unchanged/ })
  if (unfold && await fold.count()) await fold.click()
}

async function chooseUnit(page: Page, unit: string) {
  await page.getByRole("combobox", { name: "Interval unit" }).click()
  await page.getByRole("option", { name: unit }).click()
}

async function axeViolations(page: Page) {
  await page.addScriptTag({ path: require.resolve("axe-core") })
  return page.evaluate(async () => {
    const axe = (window as typeof window & { axe: typeof import("axe-core") }).axe
    const results = await axe.run({ runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] } })
    return results.violations.map(violation => ({ id: violation.id, nodes: violation.nodes.map(node => node.target) }))
  })
}

test("browses the service's folders to choose a library folder", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/settings")
  const field = page.getByRole("textbox", { name: "Library folder" })
  await field.fill("/srv/music/new-batch")
  await page.getByRole("button", { name: "Browse" }).click()
  const dialog = page.getByRole("dialog", { name: "Choose a folder" })
  // A folder that does not exist yet opens at its nearest existing parent.
  await expect(dialog.getByRole("list", { name: "Folders in /srv/music" })).toBeVisible()
  await expect(dialog.getByRole("button", { name: "Albums" })).toBeVisible()
  await expect(dialog.getByRole("button", { name: ".stash" })).toHaveCount(0)
  await dialog.getByLabel("Show hidden folders").check()
  await expect(dialog.getByRole("button", { name: ".stash" })).toBeVisible()

  await dialog.getByRole("navigation", { name: "Folder path" }).getByRole("button", { name: "/" }).click()
  await expect(dialog.getByRole("list", { name: "Folders in /" })).toBeVisible()
  await expect(dialog.getByRole("button", { name: "home" })).toBeFocused()
  await expect(dialog.getByRole("button", { name: "Parent folder" })).toHaveCount(0)
  await dialog.getByRole("button", { name: "srv" }).click()
  // The parent folder is always the first row below the root.
  await expect(dialog.getByRole("button", { name: "Parent folder" })).toBeFocused()
  await page.keyboard.press("ArrowDown")
  await expect(dialog.getByRole("button", { name: "music", exact: true })).toBeFocused()
  await page.keyboard.press("End")
  await expect(dialog.getByRole("button", { name: "music-sync" })).toBeFocused()
  await page.keyboard.press("ArrowUp")
  await expect(dialog.getByRole("button", { name: "music", exact: true })).toBeFocused()
  await page.keyboard.press("Enter")
  await expect(dialog.getByRole("list", { name: "Folders in /srv/music" })).toBeVisible()
  await dialog.getByRole("button", { name: "Albums" }).click()
  await expect(dialog.getByText("No subfolders")).toBeVisible()
  await dialog.getByRole("button", { name: "Parent folder" }).click()
  expect(await axeViolations(page)).toEqual([])
  await dialog.getByRole("button", { name: "Use this folder" }).click()
  await expect(dialog).toBeHidden()
  await expect(field).toHaveValue("/srv/music")
  await page.getByRole("main").getByRole("button", { name: "Move library" }).click()
  await page.getByRole("alertdialog").getByRole("button", { name: "Move library" }).click()
  expect(writes).toContainEqual({ path: "/srv/music" })
})

test("saves pasted or uploaded cookies without showing them again", async ({ page }) => {
  const writes = await mockApi(page, { noCookies: true })
  await page.goto("/#/settings")
  const section = page.getByRole("region", { name: "YouTube cookies" })
  const save = section.getByRole("button", { name: "Save cookies" })
  await save.click()
  await expect(section.getByText("Paste the export or choose a file.")).toBeVisible()
  const text = section.getByLabel("Cookie export")
  await text.fill("name=value")
  await save.click()
  await expect(section.getByText(/This is not a Netscape cookie export/)).toBeVisible()
  await expect(text).toHaveAttribute("aria-invalid", "true")
  expect(writes).toHaveLength(0)

  const pasted = "\n# Netscape HTTP Cookie File\n.example.test\tTRUE\t/\tFALSE\t0\tfixture\tpasted_marker\n"
  await text.fill(pasted)
  await save.click()
  await expect(page.getByText("Cookies saved")).toBeVisible()
  expect(writes).toContainEqual({ cookies: pasted.trimStart() })
  await expect(text).toHaveValue("")
  await expect(section.getByRole("button", { name: "Replace cookies" })).toBeVisible()

  await section.getByRole("button", { name: "File", exact: true }).click()
  await expect(section.getByText("No file chosen")).toBeVisible()
  const exported = "# Netscape HTTP Cookie File\n.example.test\tTRUE\t/\tFALSE\t0\tfixture\tfile_marker\n"
  await section.locator("input[type=file]").setInputFiles({ name: "export.txt", mimeType: "text/plain", buffer: Buffer.from(exported) })
  await expect(section.getByText("export.txt")).toBeVisible()
  await section.getByRole("button", { name: "Replace cookies" }).click()
  await expect.poll(() => writes).toContainEqual({ cookies: exported })
  await expect(section.getByText("No file chosen")).toBeVisible()
  await expect(page.getByText(/file_marker|pasted_marker/)).toHaveCount(0)
})

test("switches theme and accent and keeps them for the next visit", async ({ page }) => {
  await mockApi(page)
  await page.goto("/#/settings")
  const root = page.locator("html")
  await expect(root).toHaveAttribute("data-theme", "dark")
  await expect(root).toHaveClass(/dark/)
  await page.getByRole("button", { name: "Light" }).click()
  await page.getByRole("radio", { name: "Teal" }).check()
  await expect(root).toHaveAttribute("data-theme", "light")
  await expect(root).toHaveAttribute("data-accent", "teal")
  await expect(root).not.toHaveClass(/dark/)
  await page.reload()
  await expect(root).toHaveAttribute("data-theme", "light")
  await expect(page.getByRole("radio", { name: "Teal" })).toBeChecked()
  // Every accent keeps AA contrast in both themes.
  for (const theme of ["Light", "Dark"]) {
    await page.getByRole("button", { name: theme }).click()
    for (const accent of ["Amber", "Sky", "Teal", "Pink"]) {
      await page.getByRole("radio", { name: accent }).check()
      expect(await axeViolations(page), `${theme} ${accent}`).toEqual([])
    }
  }
  await page.emulateMedia({ colorScheme: "light" })
  await page.getByRole("button", { name: "System" }).click()
  await expect(root).toHaveAttribute("data-theme", "light")
  await page.emulateMedia({ colorScheme: "dark" })
  await expect(root).toHaveAttribute("data-theme", "dark")
})

test("opens imported playlists without offering a YouTube URL edit", async ({ page }) => {
  await mockApi(page, { local: true })
  await page.goto("/#/sources")
  await expect(page.getByText(/Imported.playlist, 2.tracks/)).toBeVisible()
  await page.getByRole("link", { name: "Road Trip", exact: true }).click()
  await expect(page.getByLabel("YouTube URL")).toHaveCount(0)
  await expect(page.getByRole("button", { name: "Remove source" })).toBeVisible()
  await openTracks(page)
  // Unchanged, it shows as one list.
  await expect(page.getByText("Matches the imported playlist")).toBeVisible()
  await expect(page.getByRole("heading", { name: "Imported playlist" })).toHaveCount(0)
})

test("shows the result of an action in a bubble over the content without moving the page", async ({ page }) => {
  await page.clock.install()
  await mockApi(page)
  await page.goto("/#/sources")
  const heading = page.getByRole("heading", { name: "Sources", exact: true })
  const before = await heading.boundingBox()

  await page.route("**/api/sync", route => route.fulfill({ status: 409, json: { message: "Another job is running. Try again when it finishes." } }))
  await page.getByRole("button", { name: "Sync all" }).click()
  const failed = page.getByRole("alert").filter({ hasText: "Another job is running" })
  await expect(failed).toBeVisible()
  expect(await heading.boundingBox()).toEqual(before)
  const bubble = await page.locator(".bubble").boundingBox()
  const main = await page.locator("main").evaluate(el => {
    const box = el.getBoundingClientRect(), style = getComputedStyle(el)
    return { left: box.left + parseFloat(style.paddingLeft), right: box.right - parseFloat(style.paddingRight) }
  })
  expect(bubble!.x).toBeCloseTo(main.left, 0)
  expect(bubble!.x + bubble!.width).toBeCloseTo(main.right, 0)
  expect(bubble!.y + bubble!.height).toBeLessThanOrEqual(page.viewportSize()!.height)
  await page.clock.fastForward(10_000)
  await expect(failed).toBeVisible()
  await failed.getByRole("button", { name: "Dismiss message" }).click()
  await expect(failed).toBeHidden()

  await page.unroute("**/api/sync")
  await page.getByRole("button", { name: "Sync all" }).click()
  const done = page.getByRole("status").filter({ hasText: "Sync started" })
  await expect(done).toBeVisible()
  await page.clock.fastForward(5_500)
  await expect(done).toBeHidden()
})

test("lists every track under its first letter and sorts by another field", async ({ page }) => {
  await mockApi(page)
  const assets: Asset[] = [
    { id: "TTTTTTT0001", title: "Zebra Crossing", artist: "Beta Band", album: "Night", path: "a/1.opus" },
    { id: "TTTTTTT0002", title: "apple tree", artist: "Zeta", album: "Morning", path: "a/2.opus" },
    { id: "TTTTTTT0003", title: "Éclair", artist: "Alpha", album: "Night", path: "a/3.opus" },
    { id: "TTTTTTT0004", title: "99 Problems", artist: "Alpha", album: null, path: "a/4.opus" },
  ]
  await page.route("**/api/status", route => route.fulfill({ json: { tracks: 4, albums: 2, assets,
    settings: { cookies_configured: true, navidrome_configured: false } } }))
  await page.goto("/#/library")
  const list = page.getByRole("list", { name: "Tracks" })
  await expect(list.getByRole("heading")).toHaveText(["A", "E", "Z", "#"])
  await expect(list.locator(".record-title")).toHaveText(["apple tree", "Éclair", "Zebra Crossing", "99 Problems"])

  await page.getByRole("combobox", { name: "Sort by" }).click()
  await page.getByRole("option", { name: "Artist" }).click()
  await expect(list.getByRole("heading")).toHaveText(["A", "B", "Z"])
  await expect(list.locator(".record-title")).toHaveText(["99 Problems", "Éclair", "Zebra Crossing", "apple tree"])

  // Every word of the search has to match, in any field.
  await page.getByLabel("Search library").fill("night alpha")
  await expect(list.locator(".record-title")).toHaveText(["Éclair"])

  await page.reload()
  await expect(page.getByRole("combobox", { name: "Sort by" })).toHaveText("Artist")
  await expect(page.getByRole("button", { name: "Tracks" })).toHaveAttribute("aria-pressed", "true")
})

test("renders only the tracks on screen and jumps to a letter", async ({ page }) => {
  await mockApi(page)
  const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
  const assets: Asset[] = Array.from({ length: 2000 }, (_, index) => ({
    id: `V${String(index).padStart(10, "0")}`, title: `${letters[index % 26]}ight drive ${index}`, artist: "Example Artist",
    album: `Album ${index % 40}`, path: `Artists/Example/${index}.opus`,
  }))
  await page.route("**/api/status", route => route.fulfill({ json: { tracks: assets.length, albums: 40, assets,
    settings: { cookies_configured: true, navidrome_configured: false } } }))
  await page.goto("/#/library")
  const list = page.getByRole("list", { name: "Tracks" })
  await expect(list.locator(".asset-row").first()).toBeVisible()
  expect(await list.locator(".asset-row").count()).toBeLessThan(60)

  await page.getByRole("button", { name: "Jump to Q" }).click()
  await expect(list.getByRole("heading", { name: "Q", exact: true })).toBeInViewport()
  await expect(list.locator(".record-title").filter({ hasText: /^Qight drive 16$/ })).toBeVisible()

  // Albums and folders render their tracks only when opened.
  await page.getByRole("button", { name: "Albums" }).click()
  await expect(page.locator("details.album")).toHaveCount(40)
  await expect(page.locator(".album-list .asset-row")).toHaveCount(0)
  await page.locator("details.album summary").first().click()
  await expect(page.locator(".album-list .asset-row")).toHaveCount(50)
})

test("shows the shape of the page while it loads", async ({ page }) => {
  await mockApi(page)
  let release = () => {}
  const held = new Promise<void>(resolve => { release = resolve })
  await page.route("**/api/status", async (route) => {
    await held
    await route.fallback()
  })
  await page.goto("/#/library")
  const loading = page.getByRole("status").filter({ hasText: "Loading library…" })
  await expect(loading).toBeVisible()
  await expect(loading.locator(".skeleton").first()).toBeVisible()
  await expect(page.getByLabel("Search library")).toBeVisible()
  release()
  await expect(loading).toHaveCount(0)
  await expect(page.getByRole("button", { name: "Play Morning Cut" })).toBeVisible()
})

test("switches to a long album list at once and adds the rest in steps", async ({ page }) => {
  await mockApi(page)
  const assets: Asset[] = Array.from({ length: 900 }, (_, index) => ({
    id: `W${String(index).padStart(10, "0")}`, title: `Song ${index}`, artist: "Example Artist",
    album: `Album ${String(index % 300).padStart(3, "0")}`, path: `Albums/${index % 300}/${index}.opus`,
    cover_url: `/api/library/W${index}/cover?v=1`,
  }))
  const requested = new Set<string>()
  await page.route("**/api/status", route => route.fulfill({ json: { tracks: assets.length, albums: 300, assets,
    settings: { cookies_configured: true, navidrome_configured: false } } }))
  await page.route("**/cover?v=1", (route) => {
    requested.add(new URL(route.request().url()).pathname)
    return route.fulfill({ contentType: "image/png", body: coverImage })
  })
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Albums" }).click()
  await expect(page.locator("details.album").first()).toBeVisible()
  await expect(page.locator("details.album")).toHaveCount(300)
  await expect(page.locator("details.album").last()).toContainText("Album 299")
  // Covers far below the screen are not fetched until they scroll near.
  await expect.poll(() => requested.size).toBeGreaterThan(0)
  expect(requested.size).toBeLessThan(60)
  expect(await page.locator("details.album").last().locator("img").count()).toBe(0)
  await page.locator("details.album").last().scrollIntoViewIfNeeded()
  await expect(page.locator("details.album").last().locator("img")).toHaveCount(1)
})

test("folds a review section away and keeps it folded", async ({ page }) => {
  await mockApi(page, { groupedCandidates: true })
  await page.goto("/#/review")
  const toggle = page.getByRole("button", { name: /^To decide/ })
  await expect(toggle).toHaveAttribute("aria-expanded", "true")
  const card = page.locator(".review-card").filter({ hasText: "Morning Cut" })
  await expect(card).toBeVisible()
  await toggle.click()
  await expect(toggle).toHaveAttribute("aria-expanded", "false")
  await expect(card).toBeHidden()
  await page.reload()
  await expect(page.getByRole("button", { name: /^To decide/ })).toHaveAttribute("aria-expanded", "false")
  await page.getByRole("button", { name: /^To decide/ }).press("Enter")
  await expect(card).toBeVisible()
})

test("shows a playlist that matches YouTube as one list until it is edited", async ({ page }) => {
  await mockApi(page)
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto("/#/sources/1")
  await openTracks(page, false)
  await expect(page.getByRole("region", { name: "YouTube original" })).toHaveCount(0)
  await expect(page.getByRole("heading", { name: "Shared playlist" })).toHaveCount(0)
  await expect(page.getByRole("button", { name: /^Show \d+ unchanged/ })).toHaveCount(0)
  await expect(page.getByRole("region", { name: "Shared playlist" }).locator(".track-row")).toHaveCount(2)
  // Once edited, the original shows beside it with every row.
  await page.getByTestId("effective-tracks").getByRole("button", { name: "Move Evening Edit up" }).click()
  await expect(page.getByRole("region", { name: "YouTube original" }).locator(".track-row")).toHaveCount(2)
  await expect(page.getByRole("heading", { name: "Shared playlist" })).toBeVisible()
})

test("opens a downloaded track in the library and a missing one in Review", async ({ page }) => {
  await mockApi(page, { groupedCandidates: true })
  const entries = [
    { id: "source-a", track_id: "AAAAAAA0001", title: "Morning Cut", asset: "AAAAAAA0001" },
    { id: "source-e", track_id: "EEEEEEE0005", title: "Lost Take", missing: "unavailable" },
  ]
  await page.route("**/api/sources/1/playlist", route => route.fulfill({ json: { upstream: entries, effective: entries, has_overlay: false, revision: "before" } }))
  await page.goto("/#/sources/1")
  await openTracks(page)
  const shared = page.getByTestId("effective-tracks")
  await shared.getByRole("link", { name: "Morning Cut" }).click()
  await expect(page).toHaveURL(/#\/library$/)
  await expect(page.locator(".asset-row[data-focus]")).toContainText("Morning Cut")

  await page.goBack()
  await page.getByTestId("effective-tracks").waitFor()
  await page.getByTestId("effective-tracks").getByRole("link", { name: "Lost Take" }).click()
  await expect(page).toHaveURL(/#\/review$/)
  // The track comes first, in a section that opens for it.
  const first = page.locator(".review-card").first()
  await expect(first).toHaveAttribute("data-focus", "true")
  await expect(first).toContainText("Unrelated Version")
})

test("pauses, resumes and stops a running sync from Activity", async ({ page }) => {
  await mockApi(page)
  const actions: string[] = []
  let job = { id: 8, kind: "sync", status: "running", phase: "sync", message: "Abendmix: track 3 of 40", current: 0, total: 1,
    started_at: "2026-12-10T09:00:00Z", requested: null as string | null }
  await page.route("**/api/jobs", route => route.fulfill({ json: [job] }))
  await page.route("**/api/jobs/8", route => {
    const { action } = route.request().postDataJSON() as { action: string }
    actions.push(action)
    job = action === "resume" ? { ...job, status: "running", requested: null } : { ...job, requested: action }
    return route.fulfill({ status: 204 })
  })
  await page.goto("/#/jobs")
  await page.getByRole("button", { name: /^Pause / }).click()
  await expect(page.getByText("Pauses after the current track")).toBeVisible()
  await expect(page.getByRole("button", { name: /^Pause / })).toBeDisabled()
  job = { ...job, status: "paused" }
  await page.reload()
  await page.getByRole("button", { name: /^Resume / }).click()
  await expect(page.getByRole("button", { name: /^Pause / })).toBeEnabled()
  await page.getByRole("button", { name: /^Stop / }).click()
  await expect(page.getByText("Stops after the current track")).toBeVisible()
  expect(actions).toEqual(["pause", "resume", "stop"])
})

test("unfolds a job in browsers whose stylesheet cannot animate a disclosure", async ({ page }) => {
  // A browser without ::details-content: the page animates the height itself.
  await page.addInitScript(() => {
    const supports = CSS.supports.bind(CSS)
    CSS.supports = ((condition: string, value?: string) => condition === "selector(::details-content)" ? false
      : value === undefined ? supports(condition) : supports(condition, value)) as typeof CSS.supports
    document.addEventListener("DOMContentLoaded", () => document.head.append(Object.assign(document.createElement("style"),
      { textContent: "details::details-content { transition: none !important; }" })))
  })
  await mockApi(page, { steps: true })
  await page.goto("/#/jobs")
  const entry = page.locator("details.job-entry").first()
  await expect(entry).not.toHaveAttribute("open")
  // Heights over the fold, sampled from the click on.
  const height = () => entry.evaluate(details => Math.round(details.getBoundingClientRect().height))
  const unfold = async () => {
    await entry.locator("summary").click()
    const heights: number[] = []
    for (let i = 0; i < 12; i++) { heights.push(await height()); await page.waitForTimeout(35) }
    return heights
  }
  const closed = await height()
  const opening = await unfold()
  const open = opening.at(-1)!
  expect(open).toBeGreaterThan(closed + 40)
  expect(opening.some(height => height > closed + 5 && height < open - 5), `heights: ${opening.join(" ")}`).toBe(true)
  await expect(entry).toHaveAttribute("open", "")
  await expect(entry.getByText("Albums and genres")).toBeVisible()

  const closing = await unfold()
  expect(closing.some(height => height > closed + 5 && height < open - 5), `heights: ${closing.join(" ")}`).toBe(true)
  expect(closing.at(-1)).toBe(closed)
  await expect(entry).not.toHaveAttribute("open")
  // The keyboard opens it the same way.
  await entry.locator("summary").focus()
  await page.keyboard.press("Enter")
  await expect(entry).toHaveAttribute("open", "")
})

test("adds several library tracks at once from a picker that searches as soon as it opens", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/sources/1")
  await openTracks(page)
  await page.getByRole("button", { name: "Add from library" }).click()
  const search = page.getByRole("textbox", { name: "Search the library" })
  await expect(search).toBeFocused()
  const options = page.getByRole("listbox", { name: "Library tracks" }).getByRole("option")
  await expect(options.filter({ hasText: "Morning Cut" })).toContainText("In playlist")
  await search.fill("nothing like this")
  await expect(page.getByText("No matching tracks")).toBeVisible()
  await search.fill("morning")
  await expect(options).toHaveCount(1)
  await page.keyboard.press("ArrowDown")
  await page.keyboard.press("Enter")
  await expect(options.first()).toHaveAttribute("aria-selected", "true")
  await expect(page.getByText("1 selected")).toBeVisible()
  await page.getByRole("button", { name: "Add track" }).click()
  await expect(page.getByRole("listbox", { name: "Library tracks" })).toHaveCount(0)
  await expect(page.getByText("Track added at the end")).toBeVisible()
  await expect(page.getByTestId("effective-tracks").locator(".track-row")).toHaveCount(3)
  await page.getByRole("button", { name: "Save playlist" }).click()
  await expect(page.getByText("Local changes saved", { exact: true })).toBeVisible()
  expect(writes.at(-1)).toEqual({ revision: "before", entries: [
    { id: "source-a", track_id: "AAAAAAA0001" }, { id: "source-b", track_id: "BBBBBBB0002" }, { track_id: "AAAAAAA0001" }] })
})
