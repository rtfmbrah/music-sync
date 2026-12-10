import { expect, test } from "@playwright/test"
import { mockApi, silentWav } from "./support/api"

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

test("glides to the sung line and lets lines light up and fade back instead of switching", async ({ page }) => {
  // A line every five seconds of a four-minute song, so the sung line holds while the test looks.
  const clock = (seconds: number) => `${String(Math.floor(seconds / 60)).padStart(2, "0")}:${String(seconds % 60).padStart(2, "0")}.00`
  const lines = Array.from({ length: 40 }, (_, index) => `[${clock(index * 5)}]Line ${index + 1}`).join("\n")
  await mockApi(page, { lyrics: lines })
  // Served in ranges, as the service does, so the page can seek in it.
  const audio = silentWav(240)
  await page.route("**/api/library/AAAAAAA0001/audio", (route) => {
    const start = Number(/bytes=(\d+)-/.exec(route.request().headers().range ?? "")?.[1] ?? 0)
    return route.fulfill({ status: 206, contentType: "audio/wav", body: audio.subarray(start),
      headers: { "accept-ranges": "bytes", "content-range": `bytes ${start}-${audio.length - 1}/${audio.length}` } })
  })
  await page.goto("/#/library")
  await page.getByRole("button", { name: "Play Morning Cut" }).click()
  await page.getByRole("region", { name: "Player" }).getByRole("button", { name: "Show lyrics" }).click()
  const sheet = page.getByRole("dialog", { name: "Morning Cut" })
  const body = sheet.locator(".lyrics-body")
  const target = sheet.getByRole("button", { name: /Line 30$/ })
  await expect(target).toBeAttached()
  // A click from the page itself, so the test does not scroll the line into view first.
  await target.evaluate(element => (element as HTMLElement).click())
  await expect(target).toHaveAttribute("aria-current", "true")
  await page.waitForTimeout(90)
  const midway = await body.evaluate(element => element.scrollTop)
  expect(midway).toBeGreaterThan(0)
  await page.waitForTimeout(900)
  const settled = await body.evaluate(element => element.scrollTop)
  expect(settled).toBeGreaterThan(midway)
  // The sung line rests about a third of the way down the panel.
  const place = await target.evaluate(element => {
    const box = element.closest(".lyrics-body")!.getBoundingClientRect()
    const line = element.getBoundingClientRect()
    return (line.top + line.height / 2 - box.top) / box.height
  })
  expect(place).toBeGreaterThan(.25)
  expect(place).toBeLessThan(.42)
  // Colour and scale ease over time; the weight stays, so the line does not reflow.
  const motion = await target.evaluate(element => ({ line: getComputedStyle(element).transitionDuration, text: getComputedStyle(element.querySelector(".lyric-text")!).transitionProperty, weight: getComputedStyle(element).fontWeight }))
  expect(motion.line).toContain("0.6s")
  expect(motion.text).toBe("transform")
  expect(motion.weight).toBe("600")
})
