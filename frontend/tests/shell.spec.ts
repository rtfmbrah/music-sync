import { expect, test } from "@playwright/test"
import { mockApi } from "./support/api"
import { axeViolations } from "./support/page"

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
  expect(await axeViolations(page)).toEqual([])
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
      else { expect(nav!.y + nav!.height).toBeCloseTo(480 - 12, 0) }
      await expect(page.getByRole("navigation").getByRole("link", { name: "Settings" })).toBeInViewport()
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width)
    }
  }
  await page.getByRole("navigation").getByRole("link", { name: "Sources" }).focus()
  await page.keyboard.press("Enter")
  await expect(page.getByRole("heading", { name: "Sources", exact: true })).toBeVisible()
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

test("floats the navigation as a pill on a phone, with the page actions above it", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 })
  await mockApi(page)
  await page.goto("/#/sources")
  const nav = page.getByRole("navigation", { name: "Main navigation" })
  const box = (await nav.boundingBox())!
  // Clear of the screen's edges and centred.
  expect(box.x).toBeGreaterThan(8)
  expect(844 - (box.y + box.height)).toBeGreaterThan(8)
  expect(Math.abs(box.x + box.width / 2 - 195)).toBeLessThan(2)
  await expect(nav).toHaveCSS("border-radius", /px/)
  const actions = (await page.locator(".page-header > .page-actions").boundingBox())!
  expect(actions.y + actions.height).toBeLessThan(box.y)
  await nav.getByRole("link", { name: "Library" }).click()
  await expect(page).toHaveURL(/#\/library$/)
})
