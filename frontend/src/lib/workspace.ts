import { m } from "./i18n"
import { computed, inject, onMounted, onUnmounted, provide, ref, type InjectionKey } from "vue"
import { api, type Candidate, type Job, type Source, type Status } from "./api"
import { isActive } from "./format"

const workspaceKey: InjectionKey<ReturnType<typeof provideWorkspace>> = Symbol("music sync workspace")

export function messageOf(error: unknown) {
  return error instanceof Error ? error.message : m.actionFailed
}

/** The result of an action: it floats over the page until it times out or is dismissed. */
export interface Notice { id: number; text: string; tone: "success" | "error" }

export function provideWorkspace() {
  const sources = ref<Source[]>([])
  const jobs = ref<Job[]>([])
  const candidates = ref<Candidate[]>([])
  const status = ref<Status>()
  const loading = ref(true)
  const error = ref("")
  const jobError = ref("")
  const notice = ref<Notice | null>(null)
  let noticeId = 0
  const activeJob = computed(() => jobs.value.find(isActive))
  const pendingCandidates = computed(() => candidates.value.filter(candidate => ["pending", "proposed", "review"].includes(candidate.status)))
  let pendingPoll: ReturnType<typeof setTimeout> | undefined
  let stopped = false
  let jobsRevision = 0
  let workspaceRevision = 0

  async function refresh() {
    const attempt = ++workspaceRevision
    try {
      const [nextSources, nextStatus, nextCandidates] = await Promise.all([api.sources(), api.status(), api.candidates()])
      if (attempt === workspaceRevision) {
        sources.value = nextSources
        status.value = nextStatus
        candidates.value = nextCandidates
        error.value = ""
      }
    } catch (problem) {
      if (attempt === workspaceRevision)
        error.value = messageOf(problem)
    } finally {
      if (attempt === workspaceRevision)
        loading.value = false
    }
  }

  async function refreshJobs() {
    const attempt = ++jobsRevision
    try {
      const next = await api.jobs()
      if (attempt === jobsRevision) {
        const previous = new Map(jobs.value.map(job => [job.id, job.status]))
        jobs.value = [...next].sort((a, b) => b.id - a.id)
        jobError.value = ""
        if (error.value || next.some(job => !isActive(job) && previous.get(job.id) !== job.status))
          void refresh()
      }
    } catch (problem) {
      if (attempt === jobsRevision)
        jobError.value = messageOf(problem)
    }
  }

  async function schedulePoll() {
    await refreshJobs()
    if (!stopped)
      pendingPoll = setTimeout(schedulePoll, activeJob.value ? 1800 : 6500)
  }

  /** Confirms an action that worked. */
  function report(text: string) {
    notice.value = text ? { id: ++noticeId, text, tone: "success" } : null
  }

  /** Reports an action that failed; the message stays until dismissed. */
  function fail(problem: unknown) {
    notice.value = { id: ++noticeId, text: typeof problem === "string" ? problem : messageOf(problem), tone: "error" }
  }

  function dismiss() {
    notice.value = null
  }

  async function startSync(sourceId?: number) {
    await api.sync(sourceId)
    report(m.syncQueued)
    await refreshJobs()
  }

  onMounted(() => { void refresh(); void schedulePoll() })
  onUnmounted(() => { stopped = true; clearTimeout(pendingPoll) })

  const workspace = { sources, jobs, candidates, status, loading, error, jobError, notice, activeJob, pendingCandidates,
    refresh, refreshJobs, report, fail, dismiss, startSync }
  provide(workspaceKey, workspace)
  return workspace
}

export function useWorkspace() {
  const workspace = inject(workspaceKey)
  if (!workspace)
    throw new Error("Music Sync workspace is unavailable")
  return workspace
}
