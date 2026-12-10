import { nextTick, reactive, watch, type Ref } from "vue"
import { reducedMotion } from "./appearance"

type Scroller = Window | HTMLElement
const running = new WeakMap<Scroller, () => void>()
const position = (target: Scroller) => target instanceof Window ? target.scrollY : target.scrollTop

/** Scrolls the window, or a scroll box, to `top` with an ease-in-out curve. A new glide of the
 * same target takes over from where the last one is; a wheel, touch or key press from the owner
 * stops it, and reduced motion jumps straight there. */
export function glide(target: Scroller, top: number) {
  running.get(target)?.()
  const start = position(target)
  const distance = top - start
  if (Math.abs(distance) < 2 || reducedMotion()) {
    target.scrollTo({ top })
    return
  }
  // Long jumps take a little longer, but never so long that the list feels slow.
  const duration = Math.min(700, 280 + Math.sqrt(Math.abs(distance)) * 2.2)
  const began = performance.now()
  let frame = 0
  const stop = () => {
    cancelAnimationFrame(frame)
    running.delete(target)
    target.removeEventListener("wheel", stop)
    target.removeEventListener("touchstart", stop)
    removeEventListener("keydown", stop)
  }
  target.addEventListener("wheel", stop, { passive: true })
  target.addEventListener("touchstart", stop, { passive: true })
  addEventListener("keydown", stop, { passive: true })
  running.set(target, stop)
  const step = (now: number) => {
    const t = Math.min(1, (now - began) / duration)
    const eased = t < .5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2
    target.scrollTo({ top: start + distance * eased })
    if (t < 1) frame = requestAnimationFrame(step)
    else stop()
  }
  frame = requestAnimationFrame(step)
}

/** Scrolls the window to `top`, as {@link glide} does. */
export function glideTo(top: number) {
  glide(window, top)
}

/** Follows the end of a growing scroll box, like a log, until the owner scrolls away from it;
 * back at the end it follows again. Also reports whether more lies above or below, for the
 * edge fades. `follow` says whether the box grows now; `size` changes when it does. */
export function useFollowEnd(box: Readonly<Ref<HTMLElement | null>>, follow: () => boolean, size: () => number) {
  const more = reactive({ above: false, below: false })
  let following = follow()
  function measure() {
    const element = box.value
    if (!element) return
    more.above = element.scrollTop > 2
    more.below = element.scrollHeight - element.scrollTop - element.clientHeight > 2
  }
  // Only the owner moves the box away from its end; scrolling back there resumes following.
  function scrolled() {
    measure()
    following = !more.below
  }
  watch([size, box], async () => {
    await nextTick()
    const element = box.value
    if (element && follow() && following) element.scrollTop = element.scrollHeight
    measure()
  }, { immediate: true })
  return { more, scrolled }
}
