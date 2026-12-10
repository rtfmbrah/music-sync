import { reactive, watch } from "vue"

// Appearance belongs to the browser that shows the UI, not to the service, so it stays in
// localStorage. The tokens themselves live in styles/theme.css under [data-theme] and [data-accent].
export const themes = ["system", "dark", "light"] as const
export const accents = ["amber", "sky", "teal", "pink"] as const
export type Theme = (typeof themes)[number]
export type Accent = (typeof accents)[number]

const key = "music-sync.appearance"
const query = typeof matchMedia === "function" ? matchMedia("(prefers-color-scheme: light)") : undefined

function stored(): { theme: Theme; accent: Accent } {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "{}")
    return {
      theme: themes.includes(value.theme) ? value.theme : "dark",
      accent: accents.includes(value.accent) ? value.accent : "amber",
    }
  } catch {
    return { theme: "dark", accent: "amber" }
  }
}

export const appearance = reactive(stored())

function apply() {
  const light = appearance.theme === "light" || (appearance.theme === "system" && !!query?.matches)
  const root = document.documentElement
  // Switch every colour at once instead of letting each control fade on its own.
  root.classList.add("theme-switching")
  requestAnimationFrame(() => requestAnimationFrame(() => root.classList.remove("theme-switching")))
  root.dataset.theme = light ? "light" : "dark"
  root.dataset.accent = appearance.accent
  // shadcn-vue components read their dark variants from this class.
  root.classList.toggle("dark", !light)
}

export function initAppearance() {
  apply()
  query?.addEventListener("change", apply)
  watch(appearance, () => {
    try { localStorage.setItem(key, JSON.stringify(appearance)) } catch { /* private mode: keep it for this visit */ }
    apply()
  })
}
