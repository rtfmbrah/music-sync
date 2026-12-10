import { expect, test } from "@playwright/test"
import { mockApi } from "./support/api"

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

test("opens a finished job into its steps from start to end", async ({ page }) => {
  await mockApi(page, { steps: true })
  await page.goto("/#/jobs")
  const entry = page.locator("details.job-entry").first()
  const steps = entry.getByRole("list", { name: "Steps" })
  await expect(steps).toBeHidden()
  // How the job ended is said once, under its title; the route only marks where it ended.
  await expect(entry.locator(".job-status")).toHaveText("Sync complete")
  await entry.locator("summary").click()
  await expect(steps.getByRole("listitem")).toHaveText([
    /^Started/, /^Abendmix\s*2 new tracks/, /^Albums and genres\s*0 track\(s\) moved/, /^Lyrics\s*Found for 46 of 100 track\(s\); LRCLIB asked to wait/, /^Finished.*3 min 23 s$/,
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
  // What the job is doing shows once, under its title, and not again in its running step.
  const entry = page.locator("details.job-entry").first()
  await expect(entry.locator(".job-status")).toHaveText("Abendmix: track 20 of 400")
  await expect(entry.locator(".job-step-summary")).toHaveCount(0)
  await expect(entry.getByRole("progressbar")).toHaveCount(0)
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
