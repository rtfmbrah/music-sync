import { useIntervalFn } from "@vueuse/core"
import { onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue"
import { api, ApiError, type Schedule } from "@/lib/api"
import { cronFields } from "@/lib/cron"
import { m } from "@/lib/i18n"
import { messageOf } from "@/lib/workspace"

/** The longest interval the service accepts, in minutes. */
export const maxMinutes = 30 * 24 * 60

/** The expression a switch to cron starts from when none was typed yet. */
const firstCron = "0 3 * * *"

/**
 * The automatic sync schedule, saved as the owner changes it. The switch and the choice between
 * interval and cron save at once. A typed interval or expression saves after a short pause, and
 * an expression only once it has five fields. The service is asked every 30 seconds for the
 * next run without replacing what the owner is changing.
 */
export function useSchedule() {
  const saved = shallowRef<Schedule>()
  const enabled = ref(false)
  const mode = ref<"interval" | "cron">("interval")
  const minutes = ref(60)
  const cron = ref("")
  const error = ref("")
  const loadError = ref("")
  // An interval set elsewhere that is not whole minutes, kept until the owner changes it.
  let seconds: number | undefined
  let timer: ReturnType<typeof setTimeout> | undefined
  let saving = false
  // Counts edits and saves, so an answer older than the latest change is not applied.
  let revision = 0

  function apply(value: Schedule) {
    saved.value = value
    enabled.value = value.enabled
    mode.value = value.cron ? "cron" : "interval"
    if (value.cron) cron.value = value.cron
    minutes.value = Math.max(1, Math.round(value.interval_seconds / 60))
    seconds = value.interval_seconds % 60 ? value.interval_seconds : undefined
  }

  function wanted() {
    return { enabled: enabled.value, interval_seconds: seconds ?? minutes.value * 60, cron: mode.value === "cron" ? cron.value.trim() : null }
  }

  function unchanged() {
    const want = wanted()
    const have = saved.value!
    return want.enabled === have.enabled && want.interval_seconds === have.interval_seconds && want.cron === (have.cron ?? null)
  }

  async function load() {
    const asked = revision
    try {
      const value = await api.schedule()
      loadError.value = ""
      if (asked !== revision) return
      // A change still waiting, or one that cannot be saved, stays in the form.
      if (timer || saving || (saved.value && !unchanged())) saved.value = value
      else apply(value)
    } catch (failure) {
      if (!saved.value) loadError.value = messageOf(failure)
    }
  }

  async function save() {
    clearTimeout(timer)
    timer = undefined
    const want = wanted()
    if (want.cron !== null && !cronFields(want.cron)) {
      error.value = m.cronInvalid
      return
    }
    if (want.cron === null && (!Number.isInteger(minutes.value) || minutes.value < 1 || minutes.value > maxMinutes)) {
      error.value = m.scheduleInvalid
      return
    }
    error.value = ""
    const ours = ++revision
    saving = true
    try {
      const value = await api.saveSchedule(want.enabled, want.interval_seconds, want.cron)
      if (ours === revision && !timer) apply(value)
      else saved.value = value
    } catch (failure) {
      if (ours === revision) error.value = want.cron !== null && failure instanceof ApiError && failure.status === 400 ? m.cronInvalid : messageOf(failure)
    } finally {
      if (ours === revision) saving = false
    }
  }

  /** Saves the form once it differs from what the service holds, at once or after a pause. */
  const changed = (pause: number) => () => {
    if (!saved.value) return
    revision++
    clearTimeout(timer)
    timer = undefined
    if (unchanged()) {
      error.value = ""
      return
    }
    if (pause) timer = setTimeout(save, pause)
    else void save()
  }
  watch(mode, (value) => { if (value === "cron" && !cron.value.trim()) cron.value = firstCron }, { flush: "sync" })
  watch(minutes, () => { seconds = undefined }, { flush: "sync" })
  watch([enabled, mode], changed(0))
  watch(minutes, changed(500))
  watch(cron, changed(700))

  onMounted(load)
  useIntervalFn(load, 30_000)
  // Leaving the tab saves what is still waiting for its pause.
  onBeforeUnmount(() => { if (timer) void save() })

  return { saved, enabled, mode, minutes, cron, error, loadError, load }
}
