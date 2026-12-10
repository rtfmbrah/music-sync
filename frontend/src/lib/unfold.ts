import { nextTick, type Directive } from "vue"

// The page's motion: the one curve and the disclosure duration of styles/theme.css.
const easing = "cubic-bezier(.22, 1, .36, 1)"
const duration = 240

/** Whether the stylesheet animates disclosures itself, through `::details-content`. */
const native = () => typeof CSS !== "undefined" && CSS.supports("selector(::details-content)")
const still = () => matchMedia("(prefers-reduced-motion: reduce)").matches

interface Unfold { summary: HTMLElement; click: (event: MouseEvent) => void; running?: Animation }
const bound = new WeakMap<HTMLDetailsElement, Unfold>()

/** The height of the closed disclosure: its summary and its own frame. */
function closedHeight(details: HTMLDetailsElement, summary: HTMLElement) {
  const style = getComputedStyle(details)
  return summary.getBoundingClientRect().height + ["borderTopWidth", "borderBottomWidth", "paddingTop", "paddingBottom"]
    .reduce((sum, side) => sum + (Number.parseFloat(style[side as keyof CSSStyleDeclaration] as string) || 0), 0)
}

/**
 * Lets a `<details>` unfold to its height and fold back in browsers whose stylesheet cannot,
 * with the same curve and pace. Where `::details-content` works, or the owner asked for less
 * motion, the disclosure is left to the browser.
 */
export const vUnfold: Directive<HTMLDetailsElement> = {
  mounted(details) {
    const summary = details.querySelector<HTMLElement>(":scope > summary")
    if (!summary) return
    const state: Unfold = { summary, click: event => void toggle(details, state, event) }
    summary.addEventListener("click", state.click)
    bound.set(details, state)
  },
  beforeUnmount(details) {
    const state = bound.get(details)
    state?.summary.removeEventListener("click", state.click)
    state?.running?.cancel()
    bound.delete(details)
  },
}

async function toggle(details: HTMLDetailsElement, state: Unfold, event: MouseEvent) {
  if (native() || still()) return
  event.preventDefault()
  // A click while it moves turns it around from where it is.
  const from = details.getBoundingClientRect().height
  const closing = details.open && details.dataset.closing === undefined
  state.running?.cancel()
  details.style.overflow = "hidden"
  if (closing) {
    details.dataset.closing = ""
  } else {
    delete details.dataset.closing
    details.open = true
    // A lazy body renders on this click; measure once it is there.
    await nextTick()
  }
  const to = closing ? closedHeight(details, state.summary) : details.getBoundingClientRect().height
  const body = [...details.children].filter(child => child !== state.summary)
  const running = details.animate({ height: [`${from}px`, `${to}px`] }, { duration, easing })
  for (const child of body) child.animate({ opacity: closing ? [1, 0] : [0, 1] }, { duration, easing })
  state.running = running
  running.onfinish = () => {
    if (closing) {
      details.open = false
      delete details.dataset.closing
    }
    details.style.overflow = ""
    state.running = undefined
  }
}
