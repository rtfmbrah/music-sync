import { onBeforeUnmount, ref, type Ref } from "vue"

/** Where a dragged row would land: the gap's offset in the list and the position it means. */
interface Gap { top: number; position: number }

const EDGE = 72

/** Drags a row of a list by a handle, with mouse, pen or touch. Rows carry `data-before` and
 * `data-after`, the positions a drop above or below them means. The row follows the pointer,
 * the `line` element marks the gap, and the window scrolls near its edges. Escape cancels.
 * `drop` gets the dragged position and the target position before the dragged row is taken
 * out. Only the start and end of a drag change reactive state; moving touches the DOM alone,
 * so a long list does not render again on every pointer move. */
export function useRowDrag(list: Readonly<Ref<HTMLElement | null>>, line: Readonly<Ref<HTMLElement | null>>, drop: (from: number, to: number) => void) {
  const dragging = ref<number | null>(null)
  let row: HTMLElement | null = null
  let gaps: Gap[] = []
  let start = 0
  let pointer = 0
  let grabbed = 0
  let moved = false
  let target: Gap | null = null
  let frame = 0

  function measure(element: HTMLElement) {
    gaps = []
    for (const item of element.children) {
      const child = item as HTMLElement
      if (child === row || !child.offsetHeight || child.dataset.before === undefined) continue
      gaps.push({ top: child.offsetTop, position: Number(child.dataset.before) })
      gaps.push({ top: child.offsetTop + child.offsetHeight, position: Number(child.dataset.after) })
    }
  }

  function update() {
    const element = list.value
    if (!element || !row) return
    const y = pointer - element.getBoundingClientRect().top
    row.style.transform = `translateY(${y - start}px)`
    target = gaps.reduce<Gap | null>((best, gap) => !best || Math.abs(gap.top - y) < Math.abs(best.top - y) ? gap : best, null)
    if (line.value) line.value.style.top = `${target?.top ?? 0}px`
  }

  // Near the top or bottom of the window the page scrolls, so a row can travel the whole list.
  // A row grabbed near an edge stays put until the pointer moves.
  function scroll() {
    moved ||= Math.abs(pointer - grabbed) > 6
    const bottom = innerHeight - (matchMedia("(max-width: 920px)").matches ? 2.5 * EDGE : EDGE)
    const speed = !moved ? 0 : pointer < EDGE ? -(EDGE - pointer) : pointer > bottom ? pointer - bottom : 0
    if (speed) {
      scrollBy(0, Math.max(-24, Math.min(24, speed / 3)))
      update()
    }
    frame = requestAnimationFrame(scroll)
  }

  function finish(commit: boolean) {
    cancelAnimationFrame(frame)
    removeEventListener("keydown", escape, true)
    if (row) row.style.transform = ""
    const from = dragging.value
    if (commit && from !== null && target && target.position !== from && target.position !== from + 1)
      drop(from, target.position)
    row = null
    target = null
    dragging.value = null
  }

  function escape(event: KeyboardEvent) {
    if (event.key !== "Escape") return
    event.stopPropagation()
    finish(false)
  }

  function begin(event: PointerEvent, from: number) {
    const element = list.value
    const handle = event.currentTarget as HTMLElement
    if (!element || event.button !== 0 || dragging.value !== null) return
    event.preventDefault()
    row = handle.closest("li")
    if (!row) return
    handle.setPointerCapture(event.pointerId)
    measure(element)
    pointer = event.clientY
    grabbed = pointer
    moved = false
    start = pointer - element.getBoundingClientRect().top
    dragging.value = from
    update()
    // The line renders with the drag; place it once it is there.
    requestAnimationFrame(update)
    addEventListener("keydown", escape, true)
    frame = requestAnimationFrame(scroll)
    const move = (next: PointerEvent) => { pointer = next.clientY; update() }
    const end = (last: PointerEvent) => {
      // Browsers deliver moves once a frame, so the last one may not have arrived yet.
      pointer = last.clientY
      update()
      handle.removeEventListener("pointermove", move)
      handle.removeEventListener("pointerup", end)
      handle.removeEventListener("pointercancel", end)
      finish(last.type === "pointerup")
    }
    handle.addEventListener("pointermove", move)
    handle.addEventListener("pointerup", end)
    handle.addEventListener("pointercancel", end)
  }

  onBeforeUnmount(() => finish(false))
  return { begin, dragging }
}
