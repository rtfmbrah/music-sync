import { expect, test } from "@playwright/test"
import { mockApi, coverUrl, upstream, longList } from "./support/api"
import { openTracks } from "./support/page"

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
