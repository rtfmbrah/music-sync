import { expect, test } from "@playwright/test"
import { mockApi, coverImage } from "./support/api"
import { openTracks } from "./support/page"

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
