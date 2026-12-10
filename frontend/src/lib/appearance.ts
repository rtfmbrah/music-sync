import { reactive, watch } from "vue"

// Appearance belongs to the browser that shows the UI, not to the service, so it stays in
// localStorage. The tokens themselves live in styles/theme.css under [data-theme], [data-accent],
// [data-text] and [data-motion]. A colour of the owner's own is set on the root element here,
// with its contrast worked out for the theme.
export const themes = ["system", "dark", "light"] as const
export const accents = ["amber", "coral", "pink", "violet", "sky", "teal", "green", "custom"] as const
export const textSizes = ["small", "default", "large"] as const
export const motions = ["system", "reduce", "full"] as const
export type Theme = (typeof themes)[number]
export type Accent = (typeof accents)[number]
export type TextSize = (typeof textSizes)[number]
export type Motion = (typeof motions)[number]

interface Appearance { theme: Theme; accent: Accent; custom: string; text: TextSize; motion: Motion }

const key = "music-sync.appearance"
const defaults: Appearance = { theme: "dark", accent: "amber", custom: "#e8b54d", text: "default", motion: "system" }
const colorQuery = typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: light)") : undefined
const motionQuery = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : undefined
const hex = /^#[0-9a-f]{6}$/i

function stored(): Appearance {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "{}")
    return {
      theme: themes.includes(value.theme) ? value.theme : defaults.theme,
      accent: accents.includes(value.accent) ? value.accent : defaults.accent,
      custom: hex.test(value.custom) ? value.custom : defaults.custom,
      text: textSizes.includes(value.text) ? value.text : defaults.text,
      motion: motions.includes(value.motion) ? value.motion : defaults.motion,
    }
  } catch {
    return { ...defaults }
  }
}

export const appearance = reactive(stored())

/** Whether motion is reduced, by the owner's choice here or by the system's. */
export function reducedMotion() {
  return document.documentElement.dataset.motion === "reduce"
}

type Rgb = [number, number, number]
const toRgb = (value: string): Rgb => [1, 3, 5].map(index => Number.parseInt(value.slice(index, index + 2), 16)) as Rgb
const toHex = (rgb: Rgb) => `#${rgb.map(part => Math.round(part).toString(16).padStart(2, "0")).join("")}`
function luminance(rgb: Rgb) {
  const [r, g, b] = rgb.map((part) => {
    const channel = part / 255
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}
export function contrast(a: Rgb, b: Rgb) {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x)
  return (light + 0.05) / (dark + 0.05)
}
const mix = (from: Rgb, to: Rgb, amount: number) => from.map((part, index) => part + (to[index] - part) * amount) as Rgb

/**
 * The owner's colour, moved towards white on the dark theme or black on the light one until
 * it stands out 4.5:1 from the page as text and focus ring, and the text to set on it.
 */
export function accentFor(colour: string, light: boolean) {
  const page: Rgb = light ? [255, 255, 255] : [29, 30, 33]
  const towards: Rgb = light ? [0, 0, 0] : [255, 255, 255]
  const base = toRgb(colour)
  let accent = base
  for (let step = 1; step <= 20 && contrast(accent, page) < 4.5; step++) accent = mix(base, towards, step / 20)
  const ink: Rgb = [24, 25, 28]
  const paper: Rgb = [255, 255, 255]
  const text = contrast(accent, ink) >= contrast(accent, paper) ? ink : paper
  return { primary: toHex(accent), foreground: toHex(text) }
}

function apply() {
  const light = appearance.theme === "light" || (appearance.theme === "system" && !!colorQuery?.matches)
  const root = document.documentElement
  // Switch every colour at once instead of letting each control fade on its own.
  root.classList.add("theme-switching")
  requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove("theme-switching")))
  root.dataset.theme = light ? "light" : "dark"
  root.dataset.accent = appearance.accent
  if (appearance.accent === "custom") {
    const { primary, foreground } = accentFor(appearance.custom, light)
    root.style.setProperty("--swatch-custom", primary)
    root.style.setProperty("--swatch-custom-foreground", foreground)
  } else {
    root.style.removeProperty("--swatch-custom")
    root.style.removeProperty("--swatch-custom-foreground")
  }
  root.dataset.text = appearance.text
  const reduce = appearance.motion === "reduce" || (appearance.motion === "system" && !!motionQuery?.matches)
  if (reduce) root.dataset.motion = "reduce"
  else delete root.dataset.motion
  // shadcn-vue components read their dark variants from this class.
  root.classList.toggle("dark", !light)
}

export function initAppearance() {
  apply()
  colorQuery?.addEventListener("change", apply)
  motionQuery?.addEventListener("change", apply)
  watch(appearance, () => {
    try { localStorage.setItem(key, JSON.stringify(appearance)) } catch { /* private mode: keep it for this visit */ }
    apply()
  })
}
