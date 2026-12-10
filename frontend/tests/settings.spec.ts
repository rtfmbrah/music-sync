import { expect, test } from "@playwright/test"
import { mockApi } from "./support/api"
import { axeViolations } from "./support/page"

test("saves automatic sync settings as they change and checks them first", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/settings")
  const interval = page.getByLabel("Time between syncs")
  await expect(interval).toHaveAccessibleDescription(/^1 hour/)

  // The switch saves at once.
  await page.getByRole("switch", { name: "Automatic sync" }).click()
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 3600, cron: null })
  await expect(page.getByRole("status").filter({ hasText: /^Next sync/ })).toBeVisible()

  // Digits come in from the right, like a kitchen timer. A span past 30 days is refused at the field.
  await interval.press("ControlOrMeta+a")
  await interval.pressSequentially("310000")
  await expect(interval).toHaveAccessibleDescription(/31 days.*between 1 minute and 30 days/)
  await interval.press("ControlOrMeta+a")
  await interval.pressSequentially("20000")
  await expect(interval).toHaveAccessibleDescription(/^2 days$/)
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 172800, cron: null })
  expect(writes).not.toContainEqual(expect.objectContaining({ interval_seconds: 31 * 86400 }))
  await interval.press("Backspace")
  await expect(interval).toHaveAccessibleDescription(/^20 hours$/)
  await page.getByRole("button", { name: "6 hours" }).click()
  await expect(page.getByRole("button", { name: "6 hours" })).toHaveAttribute("aria-pressed", "true")
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 21600, cron: null })

  // Cron starts from a daily run, reads the expression back in words, and saves only five fields.
  await page.getByRole("button", { name: "Cron", exact: true }).click()
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 21600, cron: "0 3 * * *" })
  const cron = page.getByLabel("Cron expression")
  await expect(cron).toHaveAccessibleDescription(/At 03:00 every day/)
  const count = writes.length
  await cron.fill("0 3 * *")
  await expect(cron).toHaveAccessibleDescription(/Not a complete expression yet.*Enter five cron fields/)
  expect(writes).toHaveLength(count)
  await cron.fill("0 3 * * 1-5")
  await expect(cron).toHaveAccessibleDescription(/At 03:00 on Monday through Friday/)
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 21600, cron: "0 3 * * 1-5" })
  await expect(cron).not.toHaveAttribute("aria-invalid", "true")
  await page.getByRole("button", { name: "Every hour" }).click()
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 21600, cron: "0 * * * *" })
  await page.reload()
  await expect(page.getByLabel("Cron expression")).toHaveValue("0 * * * *")
  await page.getByRole("button", { name: "Interval", exact: true }).click()
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 21600, cron: null })
})

test("warns when YouTube rejected the cookies and leads to replacing them", async ({ page }) => {
  await mockApi(page, { cookiesRejected: true })
  await page.goto("/#/sources")
  await expect(page.getByText("YouTube rejected the cookies.")).toBeVisible()
  await page.getByRole("link", { name: "Replace cookies" }).click()
  await expect(page).toHaveURL(/#\/settings\/connections#cookies$/)
  await expect(page.getByText(/Rejected by YouTube, 9 Dec 2026/)).toBeVisible()
  await expect(page.getByLabel("Cookies", { exact: true })).toBeInViewport()
  await expect(page.getByRole("list", { name: "Connections" }).getByRole("button", { name: /YouTube.*Cookies rejected/ })).toBeVisible()
})

test("preserves a legacy second interval when only toggling the schedule", async ({ page }) => {
  const writes = await mockApi(page, { interval: 61 })
  await page.goto("/#/settings")
  await page.getByRole("switch", { name: "Automatic sync" }).click()
  await expect.poll(() => writes.at(-1)).toEqual({ enabled: true, interval_seconds: 61, cron: null })
})

test("refreshes the next run while the tab is open", async ({ page }) => {
  await page.clock.install({ time: new Date("2026-12-08T09:00:00Z") })
  await mockApi(page)
  let reads = 0
  await page.route("**/api/settings/schedule", route => {
    reads++
    return route.fulfill({ json: { enabled: true, interval_seconds: 3600,
      next_run_at: reads === 1 ? "2026-12-08T12:00:00Z" : "2026-12-09T12:00:00Z" } })
  })
  await page.goto("/#/settings")
  const next = page.getByRole("status").filter({ hasText: /^Next sync/ })
  await expect(next).toContainText("Next sync in 3 hours")
  await page.clock.fastForward(30_000)
  await expect(next).toContainText("Next sync in 27 hours")
})

test("ignores a stale schedule poll after saving and keeps a change it cannot save", async ({ page }) => {
  await page.clock.install()
  await mockApi(page)
  let reads = 0
  let releasePoll: (() => void) | undefined
  const puts: unknown[] = []
  await page.route("**/api/settings/schedule", async route => {
    if (route.request().method() === "PUT") {
      puts.push(route.request().postDataJSON())
      return route.fulfill({ json: { ...route.request().postDataJSON(), next_run_at: "2026-12-10T12:00:00Z" } })
    }
    reads++
    if (reads === 3) await new Promise<void>(resolve => { releasePoll = resolve })
    return route.fulfill({ json: { enabled: false, interval_seconds: 3600, next_run_at: null } })
  })
  await page.goto("/#/settings")
  const interval = page.getByLabel("Time between syncs")
  await expect(interval).toHaveAccessibleDescription(/^1 hour/)

  // A span the service refuses stays in the field, with its error, through a poll.
  await interval.press("ControlOrMeta+a")
  await interval.pressSequentially("310000")
  await page.clock.runFor(600)
  await expect(interval).toHaveAccessibleDescription(/31 days.*between 1 minute and 30 days/)
  await page.clock.fastForward(30_000)
  await expect.poll(() => reads).toBe(2)
  await expect(interval).toHaveAccessibleDescription(/31 days.*between 1 minute and 30 days/)

  // A poll that answers after newer changes were saved does not undo them.
  await page.clock.fastForward(30_000)
  await expect.poll(() => reads).toBe(3)
  await interval.press("ControlOrMeta+a")
  await interval.pressSequentially("200")
  await page.clock.runFor(600)
  await page.getByRole("switch", { name: "Automatic sync" }).click()
  await expect.poll(() => puts.at(-1)).toEqual({ enabled: true, interval_seconds: 7200, cron: null })
  await expect(page.getByRole("status").filter({ hasText: /^Next sync/ })).toBeVisible()
  releasePoll!()
  await page.clock.runFor(100)
  await expect(interval).toHaveAccessibleDescription(/^2 hours$/)
  await expect(page.getByRole("switch", { name: "Automatic sync" })).toBeChecked()
})

test("moves the library folder only after validation and confirmation", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/settings/library")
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

test("browses the service's folders to choose a library folder", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/settings/library")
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
  await page.goto("/#/settings/connections")
  const section = page.getByRole("region", { name: "YouTube" })
  await expect(section.getByText("No cookies", { exact: true })).toBeVisible()
  const save = section.getByRole("button", { name: "Save cookies" })
  await expect(save).toBeDisabled()
  const text = section.getByLabel("Cookies", { exact: true })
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
  await expect(section.getByText("Saved", { exact: true })).toBeVisible()

  // An uploaded file saves at once.
  const exported = "# Netscape HTTP Cookie File\n.example.test\tTRUE\t/\tFALSE\t0\tfixture\tfile_marker\n"
  await section.locator("input[type=file]").setInputFiles({ name: "export.txt", mimeType: "text/plain", buffer: Buffer.from(exported) })
  await expect.poll(() => writes).toContainEqual({ cookies: exported })
  await expect(page.getByText(/file_marker|pasted_marker/)).toHaveCount(0)
})

test("shows each connection at a glance and leads to its settings", async ({ page }) => {
  await mockApi(page, { navidrome: true })
  let checks = 0
  await page.route("**/api/settings/navidrome/check", (route) => {
    checks++
    return route.fulfill({ json: { version: "0.65.0" } })
  })
  await page.goto("/#/settings/connections")
  const overview = page.getByRole("list", { name: "Connections" })
  await expect(overview.getByRole("button", { name: "YouTube Signed in" })).toBeVisible()
  await expect(overview.getByRole("button", { name: "Navidrome Publishing off" })).toBeVisible()
  await expect.poll(() => checks).toBe(1)
  await overview.getByRole("button", { name: /Navidrome/ }).click()
  await expect(page.getByRole("heading", { name: "Navidrome" })).toBeFocused()
  await expect(page.getByRole("heading", { name: "Navidrome" })).toBeInViewport()
  await page.getByRole("button", { name: "Refresh connections" }).click()
  await expect.poll(() => checks).toBe(2)

  // Navidrome that does not answer gets a cross.
  await page.route("**/api/settings/navidrome/check", route => route.fulfill({ status: 503, json: { message: "Navidrome is unavailable." } }))
  await page.getByRole("button", { name: "Refresh connections" }).click()
  await expect(overview.getByRole("button", { name: "Navidrome Not reachable" })).toBeVisible()
})

test("sets up Navidrome with a sign-in it never shows and forgets it for a new address", async ({ page }) => {
  const writes = await mockApi(page)
  await page.goto("/#/settings/connections")
  const section = page.getByRole("region", { name: "Navidrome" })
  await expect(page.getByRole("list", { name: "Connections" }).getByRole("button", { name: "Navidrome Not set up" })).toBeVisible()
  const publish = section.getByRole("switch", { name: "Publish playlists" })
  await expect(publish).toBeDisabled()

  await section.getByLabel("Address").fill("http://navidrome.example.test")
  await section.getByRole("button", { name: "Save changes" }).click()
  await expect(section.getByText("Enter an https address. Plain http works only on this machine.")).toBeVisible()
  await section.getByLabel("Address").fill("https://navidrome.example.test")
  await section.getByLabel("Library path in Navidrome").fill("/music")
  await section.getByLabel("User").fill("listener")
  const password = section.getByLabel("Password", { exact: true })
  await password.fill("fixture-secret")
  await section.getByRole("button", { name: "Save changes" }).click()
  await expect(page.getByText("Navidrome saved")).toBeVisible()
  expect(writes).toContainEqual({ options: { navidrome_url: "https://navidrome.example.test", navidrome_library_prefix: "/music",
    navidrome_user: "listener", navidrome_password: "(secret)" } })
  await expect(password).toHaveValue("")
  await expect(password).toHaveAttribute("placeholder", "Stored")
  await expect(section.getByRole("button", { name: "Save changes" })).toBeDisabled()

  await publish.click()
  await expect.poll(() => writes.at(-1)).toEqual({ options: { navidrome_publish: true } })
  await expect(page.getByRole("list", { name: "Connections" }).getByRole("button", { name: "Navidrome Publishing" })).toBeVisible()

  // A new address forgets the sign-in given for the old one.
  await section.getByLabel("Address").fill("https://music.example.test")
  await expect(section.getByText("A new address removes the stored sign-in")).toBeVisible()
  await section.getByRole("button", { name: "Save changes" }).click()
  await expect(password).toHaveAttribute("placeholder", "")
  await section.getByRole("button", { name: "Forget connection" }).click()
  await page.getByRole("alertdialog").getByRole("button", { name: "Forget connection" }).click()
  await expect.poll(() => writes.at(-1)).toBe("forget-navidrome")
  await expect(section.getByLabel("Address")).toHaveValue("")
})

test("shows what the environment sets and saves the rest as it changes", async ({ page }) => {
  const writes = await mockApi(page, { envSet: ["pace_seconds", "navidrome_url"] })
  await page.goto("/#/settings/connections")
  const pace = page.getByLabel("Between requests")
  await expect(pace).toBeDisabled()
  await expect(pace).toHaveAccessibleDescription("Set by environment variables")
  await expect(page.getByLabel("Address")).toBeDisabled()
  await expect(page.getByLabel("Address")).toHaveAccessibleDescription("Set by environment variables")
  await expect(page.locator("#navidrome .env-badge")).toHaveCount(1)
  await expect(page.locator("#youtube .env-badge")).toHaveCount(1)
  const budget = page.getByLabel("Requests per hour")
  await budget.fill("0")
  await budget.press("Enter")
  await expect(budget).toHaveAccessibleDescription("Enter a whole number of at least 1 per hour.")
  await budget.fill("120")
  await budget.press("Enter")
  await expect.poll(() => writes.at(-1)).toEqual({ options: { hourly_budget: 120 } })
  await expect(budget).not.toHaveAttribute("aria-invalid", "true")
  const cooldown = page.getByLabel("Pause after a limit")
  await expect(cooldown).toHaveValue("30")
  await cooldown.fill("45")
  await cooldown.blur()
  await expect.poll(() => writes.at(-1)).toEqual({ options: { cooldown_seconds: 2700 } })
})

test("switches theme and accent and keeps them for the next visit", async ({ page }) => {
  await mockApi(page)
  await page.goto("/#/settings/appearance")
  const root = page.locator("html")
  const theme = page.getByRole("group", { name: "Theme" })
  await expect(root).toHaveAttribute("data-theme", "dark")
  await expect(root).toHaveClass(/dark/)
  await theme.getByRole("button", { name: "Light" }).click()
  await page.getByRole("radio", { name: "Teal" }).check()
  await expect(root).toHaveAttribute("data-theme", "light")
  await expect(root).toHaveAttribute("data-accent", "teal")
  await expect(root).not.toHaveClass(/dark/)
  await page.reload()
  await expect(root).toHaveAttribute("data-theme", "light")
  await expect(page.getByRole("radio", { name: "Teal" })).toBeChecked()
  // Every accent keeps AA contrast in both themes.
  for (const name of ["Light", "Dark"]) {
    await theme.getByRole("button", { name }).click()
    for (const accent of ["Amber", "Coral", "Pink", "Violet", "Sky", "Teal", "Green"]) {
      await page.getByRole("radio", { name: accent }).check()
      expect(await axeViolations(page), `${name} ${accent}`).toEqual([])
    }
  }
  await page.emulateMedia({ colorScheme: "light" })
  await theme.getByRole("button", { name: "System" }).click()
  await expect(root).toHaveAttribute("data-theme", "light")
  await page.emulateMedia({ colorScheme: "dark" })
  await expect(root).toHaveAttribute("data-theme", "dark")
})

test("takes a colour of the owner's own and keeps it readable in both themes", async ({ page }) => {
  await mockApi(page)
  await page.goto("/#/settings/appearance")
  const root = page.locator("html")
  await page.getByRole("radio", { name: "Your colour" }).check()
  // A dark blue on the dark theme is lightened until it stands out from the page.
  await page.getByLabel("Pick your colour").fill("#1a237e")
  await expect(root).toHaveAttribute("data-accent", "custom")
  const primary = () => root.evaluate(element => getComputedStyle(element).getPropertyValue("--primary").trim())
  const dark = await primary()
  expect(dark).not.toBe("#1a237e")
  expect(await axeViolations(page)).toEqual([])
  await page.getByRole("group", { name: "Theme" }).getByRole("button", { name: "Light" }).click()
  await expect.poll(primary).toBe("#1a237e")
  expect(await axeViolations(page)).toEqual([])
  // A pale yellow on the light theme is darkened instead.
  await page.getByLabel("Pick your colour").fill("#fff59d")
  await expect.poll(primary).not.toBe("#fff59d")
  expect(await axeViolations(page)).toEqual([])
  await page.reload()
  await expect(page.getByRole("radio", { name: "Your colour" })).toBeChecked()
  await expect(page.getByLabel("Pick your colour")).toHaveValue("#fff59d")
})

test("scales the text and reduces motion when asked, or when the system asks", async ({ page }) => {
  await mockApi(page)
  await page.goto("/#/settings/appearance")
  const root = page.locator("html")
  const size = () => root.evaluate(element => getComputedStyle(element).fontSize)
  await expect.poll(size).toBe("16px")
  await page.getByRole("group", { name: "Text size" }).getByRole("button", { name: "Large" }).click()
  await expect.poll(size).toBe("18px")
  await page.getByRole("group", { name: "Text size" }).getByRole("button", { name: "Small" }).click()
  await expect.poll(size).toBe("15px")

  const motion = page.getByRole("group", { name: "Motion" })
  await expect(root).not.toHaveAttribute("data-motion")
  await page.emulateMedia({ reducedMotion: "reduce" })
  await expect(root).toHaveAttribute("data-motion", "reduce")
  await motion.getByRole("button", { name: "Full" }).click()
  await expect(root).not.toHaveAttribute("data-motion")
  await page.emulateMedia({ reducedMotion: "no-preference" })
  await motion.getByRole("button", { name: "Reduced" }).click()
  await expect(root).toHaveAttribute("data-motion", "reduce")
  await page.reload()
  await expect(root).toHaveAttribute("data-motion", "reduce")
  await expect(root).toHaveAttribute("data-text", "small")
})

test("splits settings into tabs, each at its own address", async ({ page }) => {
  await mockApi(page)
  await page.goto("/#/settings")
  const tabs = page.getByRole("navigation", { name: "Settings sections" })
  await expect(tabs.getByRole("link", { name: "Sync" })).toHaveAttribute("aria-current", "page")
  await expect(page.getByRole("heading", { name: "Schedule" })).toBeVisible()
  await expect(page.getByRole("heading", { name: "Log", exact: true })).toBeVisible()
  await expect(page.getByRole("button", { name: "Refresh connections" })).toHaveCount(0)

  await tabs.getByRole("link", { name: "Connections" }).click()
  await expect(page).toHaveURL(/#\/settings\/connections$/)
  await expect(tabs.getByRole("link", { name: "Connections" })).toHaveAttribute("aria-current", "page")
  // The line under the open tab slides over to it.
  const under = () => tabs.evaluate((nav) => {
    const line = nav.querySelector<HTMLElement>(".page-tab-line")!.getBoundingClientRect()
    const open = nav.querySelector<HTMLElement>('[aria-current="page"]')!.getBoundingClientRect()
    return Math.abs(line.left - open.left) + Math.abs(line.width - open.width)
  })
  await expect.poll(under).toBeLessThan(1)
  await expect(tabs.getByRole("link", { name: "Sync" })).not.toHaveAttribute("aria-current")
  await expect(page.getByRole("heading", { name: "YouTube" })).toBeVisible()
  await expect(page.getByRole("button", { name: "Refresh connections" })).toBeVisible()
  await expect(page.getByRole("heading", { name: "Schedule" })).toHaveCount(0)

  await tabs.getByRole("link", { name: "Library" }).click()
  await expect(page.getByRole("heading", { name: "Library folder" })).toBeVisible()
  await tabs.getByRole("link", { name: "Appearance" }).click()
  await expect(page.getByRole("group", { name: "Accent colour" })).toBeVisible()
  await page.goBack()
  await expect(page.getByRole("heading", { name: "Library folder" })).toBeVisible()
})

test("fills the Navidrome form with what is stored", async ({ page }) => {
  await mockApi(page, { navidrome: true })
  await page.goto("/#/settings/connections")
  const section = page.getByRole("region", { name: "Navidrome" })
  await expect(section.getByLabel("Address")).toHaveValue("https://navidrome.example.test")
  await expect(section.getByLabel("User")).toHaveValue("listener")
  await expect(section.getByLabel("Password", { exact: true })).toHaveAttribute("placeholder", "Stored")
  await expect(section.getByRole("button", { name: "Save changes" })).toBeDisabled()
  await expect(section.getByRole("button", { name: "Forget connection" })).toBeVisible()
})

test("switches what a sync looks up and writes, except what the environment sets", async ({ page }) => {
  const writes = await mockApi(page, { envSet: ["lyrics"] })
  await page.goto("/#/settings/library")
  const lyrics = page.getByRole("switch", { name: "Lyrics from LRCLIB" })
  await expect(lyrics).toBeDisabled()
  await expect(lyrics).toHaveAccessibleDescription("Synced lyrics for new tracks Set by environment variables")
  // The badge sits right of the switch, not under the label as a note would.
  const [switchBox, badgeBox] = await Promise.all([lyrics.boundingBox(), page.locator("#lookup-lyrics-env").boundingBox()])
  expect(badgeBox!.x).toBeGreaterThan(switchBox!.x + switchBox!.width)
  const files = page.getByRole("switch", { name: "Playlist files" })
  await expect(files).toBeChecked()
  await files.click()
  await expect.poll(() => writes.at(-1)).toEqual({ options: { playlist_files: false } })
  await expect(files).not.toBeChecked()
})
