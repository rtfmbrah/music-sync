import { onScopeDispose, shallowRef, watch, type Ref } from "vue"

const callbacks = new WeakMap<Element, () => void>()
let observer: IntersectionObserver | undefined

function shared() {
  observer ??= new IntersectionObserver((entries) => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue
      callbacks.get(entry.target)?.()
      callbacks.delete(entry.target)
      observer?.unobserve(entry.target)
    }
  }, { rootMargin: "400px 0px" })
  return observer
}

/**
 * Becomes true once the element comes near the screen and stays true. One observer serves
 * every caller, so a list of hundreds of covers sets their image sources only as they scroll
 * into reach; assigning a cached image's source costs work even when it is off screen.
 */
export function useNearScreen(element: Ref<Element | null | undefined>) {
  const near = shallowRef(typeof IntersectionObserver === "undefined")
  if (near.value) return near
  let current: Element | null | undefined
  const release = () => {
    if (!current) return
    callbacks.delete(current)
    observer?.unobserve(current)
    current = undefined
  }
  watch(element, (target) => {
    release()
    if (!target || near.value) return
    current = target
    callbacks.set(target, () => { near.value = true; current = undefined })
    shared().observe(target)
  }, { immediate: true, flush: "post" })
  onScopeDispose(release)
  return near
}
