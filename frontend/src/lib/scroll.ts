/** Scrolls the window to `top` with an ease-in-out curve. A wheel, touch or key press from the
 * owner stops it, and reduced motion jumps straight there. */
export function glideTo(top: number) {
  const start = window.scrollY
  const distance = top - start
  if (Math.abs(distance) < 2 || matchMedia("(prefers-reduced-motion: reduce)").matches) {
    window.scrollTo({ top })
    return
  }
  // Long jumps take a little longer, but never so long that the list feels slow.
  const duration = Math.min(700, 280 + Math.sqrt(Math.abs(distance)) * 2.2)
  const began = performance.now()
  let frame = 0
  const stop = () => {
    cancelAnimationFrame(frame)
    for (const type of ["wheel", "touchstart", "keydown"] as const) removeEventListener(type, stop)
  }
  for (const type of ["wheel", "touchstart", "keydown"] as const) addEventListener(type, stop, { passive: true })
  const step = (now: number) => {
    const t = Math.min(1, (now - began) / duration)
    const eased = t < .5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2
    window.scrollTo({ top: start + distance * eased })
    if (t < 1) frame = requestAnimationFrame(step)
    else stop()
  }
  frame = requestAnimationFrame(step)
}
