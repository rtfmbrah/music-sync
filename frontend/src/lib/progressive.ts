import { computed, onScopeDispose, shallowRef, watch, type ComputedRef } from "vue"

/**
 * Renders a long list a slice per frame: the first rows show at once and the rest follow
 * without blocking input, so switching to a view of hundreds of albums does not freeze.
 */
export function useProgressive<T>(source: () => readonly T[], first = 40, step = 40): ComputedRef<readonly T[]> {
  const count = shallowRef(first)
  let frame = 0
  function grow() {
    cancelAnimationFrame(frame)
    if (count.value >= source().length) return
    frame = requestAnimationFrame(() => {
      count.value += step
      grow()
    })
  }
  watch(source, () => {
    count.value = first
    grow()
  }, { immediate: true })
  onScopeDispose(() => cancelAnimationFrame(frame))
  return computed(() => {
    const list = source()
    return list.length > count.value ? list.slice(0, count.value) : list
  })
}
