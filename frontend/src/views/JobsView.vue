<script setup lang="ts">
import { m } from "@/lib/i18n"
import { ChevronRight, RotateCw } from "@lucide/vue"
import { computed, ref } from "vue"
import ConfirmDialog from "@/components/ConfirmDialog.vue"
import { api } from "@/lib/api"
import JobControls from "@/components/JobControls.vue"
import JobDetails from "@/components/JobDetails.vue"
import JobSteps from "@/components/JobSteps.vue"
import PageHeader from "@/components/PageHeader.vue"
import PageNotice from "@/components/PageNotice.vue"
import { Button } from "@/components/ui/button"
import EmptyState from "@/components/EmptyState.vue"
import type { Job } from "@/lib/api"
import { isActive, jobTitle } from "@/lib/format"
import { vUnfold } from "@/lib/unfold"
import { useWorkspace } from "@/lib/workspace"

const { jobs, jobError, sources, refreshJobs, report } = useWorkspace()
const clearOpen = ref(false)
const refreshControl = ref<HTMLElement>()
async function clearHistory() {
  await api.clearJobs()
  await refreshJobs()
  report(m.historyCleared)
}
const running = computed(() => jobs.value.filter(isActive))
const history = computed(() => jobs.value.filter(job => !isActive(job)).slice(0, 100))

const title = (job: Job) => jobTitle(job, sources.value)
</script>

<template>
  <PageHeader :title="m.activity">
    <template #actions><Button variant="outline" :disabled="!history.length" @click="clearOpen = true">{{ m.clearHistory }}</Button><span ref="refreshControl"><Button variant="outline" @click="refreshJobs"><RotateCw aria-hidden="true" /> {{ m.refresh }}</Button></span></template>
  </PageHeader>
  <ConfirmDialog v-model:open="clearOpen" :title="m.clearHistoryTitle" :description="m.clearHistoryDescription" :confirm-text="m.clearHistory" :confirm="clearHistory" :fallback-focus="() => refreshControl?.querySelector('button') ?? null" />
  <PageNotice v-if="jobError" tone="error">{{ jobError }}
    <template #action><Button variant="outline" size="sm" @click="refreshJobs">{{ m.retry }}</Button></template>
  </PageNotice>
  <EmptyState v-if="!jobs.length && !jobError" :title="m.noJobs" />
  <section v-if="running.length" class="activity-section" aria-labelledby="running-title">
    <h2 id="running-title" class="section-title">{{ m.running }}</h2>
    <ul class="record-list">
      <li v-for="job in running" :key="job.id">
        <details v-unfold class="job-entry" open>
          <summary><ChevronRight class="folder-chevron" :size="16" aria-hidden="true" /><JobDetails :job="job" :title="title(job)" /></summary>
          <JobSteps :job="job" :sources="sources" />
        </details>
        <JobControls v-if="job.kind !== 'library'" :job="job" :title="title(job)" />
      </li>
    </ul>
  </section>
  <section v-if="history.length" class="activity-section" aria-labelledby="history-title">
    <h2 id="history-title" class="section-title">{{ m.history }}</h2>
    <ul class="record-list">
      <li v-for="job in history" :key="job.id">
        <details v-unfold class="job-entry">
          <summary><ChevronRight class="folder-chevron" :size="16" aria-hidden="true" /><JobDetails :job="job" :title="title(job)" /></summary>
          <JobSteps :job="job" :sources="sources" />
        </details>
      </li>
    </ul>
  </section>
</template>
