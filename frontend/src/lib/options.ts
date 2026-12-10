import { onMounted, ref, shallowRef } from "vue"
import { api, type Options, type OptionsChange } from "@/lib/api"
import { messageOf } from "@/lib/workspace"

/**
 * The settings for connections and lookups. Each change is saved on its own and answered with
 * the settings as the service now has them, so what the page shows is always what is stored.
 */
export function useOptions() {
  const options = shallowRef<Options>()
  const loadError = ref("")
  const saving = ref(false)

  async function load() {
    try {
      options.value = await api.options()
      loadError.value = ""
    } catch (failure) {
      if (!options.value) loadError.value = messageOf(failure)
    }
  }

  /** Saves a change. Resolves to the reason it was refused, or to "" once it is stored. */
  async function save(change: OptionsChange, call: (change: OptionsChange) => Promise<Options> = api.saveOptions) {
    saving.value = true
    try {
      options.value = await call(change)
      return ""
    } catch (failure) {
      // A refused change may still have stored part of itself.
      void load()
      return messageOf(failure)
    } finally {
      saving.value = false
    }
  }

  const forgetNavidrome = () => save({}, () => api.forgetNavidrome())

  onMounted(load)
  return { options, loadError, saving, load, save, forgetNavidrome }
}
