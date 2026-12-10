import { expect, test } from "@playwright/test"
import type { Asset } from "../src/lib/api"
import { mockApi, coverImage } from "./support/api"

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
  await expect(page.getByRole("region", { name: "Sync log" }).getByText("/state/music-sync/sync.log")).toBeVisible()
  await expect(page.getByRole("button", { name: "Copy log path" })).toBeVisible()
  await page.getByRole("navigation", { name: "Settings sections" }).getByRole("link", { name: "Connections" }).click()
  await expect(page.getByRole("region", { name: "YouTube cookies" }).getByRole("button", { name: "Replace cookies" })).toBeVisible()
  await expect(page.getByText("Configured sync interval")).toHaveCount(0)
  await expect(page.getByRole("region", { name: "Status" }).getByText("Navidrome")).toBeVisible()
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

test("drags through the tracks on a phone with a handle that names the letter, and switches views from a floating pill", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await mockApi(page)
  const letters = "ABCDEFGHIJKLMNOPQRSTUVWXYZ"
  const assets: Asset[] = Array.from({ length: 520 }, (_, index) => ({
    id: `W${String(index).padStart(10, "0")}`, title: `${letters[index % 26]}ight drive ${index}`, artist: "Example Artist",
    album: `Album ${index % 20}`, path: `Artists/Example/${index}.opus`,
  }))
  await page.route("**/api/status", route => route.fulfill({ json: { tracks: assets.length, albums: 20, assets,
    settings: { cookies_configured: true, navidrome_configured: false } } }))
  await page.goto("/#/library")
  await expect(page.getByRole("button", { name: "Jump to Q" })).toBeHidden()
  const scrubber = page.locator(".scrubber")
  // The handle waits out of sight until the page scrolls.
  await expect(scrubber).toHaveCSS("opacity", "0")
  await page.mouse.wheel(0, 1200)
  await expect(scrubber).toHaveAttribute("data-awake")

  const thumb = page.locator(".scrubber-thumb")
  const box = (await thumb.boundingBox())!
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width / 2, box.y + 300, { steps: 6 })
  const label = page.locator(".scrubber-label")
  await expect(label).toHaveText(/^[A-Z]$/)
  const sticky = page.locator(".track-letter[data-sticky] h3")
  await expect(label).toHaveText((await sticky.textContent())!)
  expect(await page.evaluate(() => scrollY)).toBeGreaterThan(2000)
  await page.mouse.up()
  await expect(label).toHaveCount(0)
  await expect(scrubber).not.toHaveAttribute("data-awake")

  // The view switch floats above the navigation and keeps working.
  const pill = page.getByRole("group", { name: "Library view" })
  const nav = (await page.locator(".rail-nav").boundingBox())!
  const pillBox = (await pill.boundingBox())!
  expect(pillBox.y + pillBox.height).toBeLessThan(nav.y)
  expect(Math.abs(pillBox.x + pillBox.width / 2 - 195)).toBeLessThan(2)
  await pill.getByRole("button", { name: "Albums" }).click()
  await expect(page.locator("details.album")).toHaveCount(20)
})
