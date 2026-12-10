import { createRequire } from "node:module"
import type { Page } from "@playwright/test"

const require = createRequire(import.meta.url)

/** Opens the folded track lists of a source, and the list itself when nothing changed. */
export async function openTracks(page: Page, unfold = true) {
  await page.getByRole("button", { name: /^Tracks/ }).click()
  await page.getByTestId("effective-tracks").waitFor()
  const fold = page.getByTestId("effective-tracks").getByRole("button", { name: /^Show \d+ unchanged/ })
  if (unfold && await fold.count()) await fold.click()
}

export async function chooseUnit(page: Page, unit: string) {
  await page.getByRole("combobox", { name: "Interval unit" }).click()
  await page.getByRole("option", { name: unit }).click()
}

export async function axeViolations(page: Page) {
  await page.addScriptTag({ path: require.resolve("axe-core") })
  return page.evaluate(async () => {
    const axe = (window as typeof window & { axe: typeof import("axe-core") }).axe
    const results = await axe.run({ runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] } })
    return results.violations.map(violation => ({ id: violation.id, nodes: violation.nodes.map(node => node.target) }))
  })
}
