import { onScopeDispose, ref } from "vue"

/** Whether a media query matches, kept current while the calling component lives. */
export function useMediaQuery(query: string) {
  const list = matchMedia(query)
  const matches = ref(list.matches)
  const change = (event: MediaQueryListEvent) => { matches.value = event.matches }
  list.addEventListener("change", change)
  onScopeDispose(() => list.removeEventListener("change", change))
  return matches
}
