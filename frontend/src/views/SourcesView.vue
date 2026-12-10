<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Ellipsis, Pencil, Plus, RefreshCw, Trash2 } from "@lucide/vue"
import { computed, ref } from "vue"
import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import ConfirmDialog from "@/components/ConfirmDialog.vue"
import EmptyState from "@/components/EmptyState.vue"
import { Skeleton } from "@/components/ui/skeleton"
import LoadingState from "@/components/LoadingState.vue"
import JobDetails from "@/components/JobDetails.vue"
import PageHeader from "@/components/PageHeader.vue"
import PageNotice from "@/components/PageNotice.vue"
import CoverArt from "@/components/CoverArt.vue"
import SourceDialog from "@/components/SourceDialog.vue"
import { api, type Source } from "@/lib/api"
import { jobTitle, sourceName } from "@/lib/format"
import { useWorkspace } from "@/lib/workspace"

const { sources, jobs, status, loading, error, activeJob, report, fail, refresh, startSync } = useWorkspace()
const editorOpen = ref(false)
const removeOpen = ref(false)
const syncBusy = ref(false)
const editing = ref<Source>()
const removing = ref<Source>()
const latestJob = computed(() => jobs.value[0])

function edit(source?: Source) {
  editing.value = source
  editorOpen.value = true
}

function remove(source: Source) {
  removing.value = source
  removeOpen.value = true
}

async function removeSource() {
  if (removing.value) {
    await api.removeSource(removing.value.id)
    report(m.sourceRemoved)
    await refresh()
  }
}

async function sync(id?: number) {
  syncBusy.value = true
  try {
    await startSync(id)
  } catch (problem) {
    fail(problem)
  } finally {
    syncBusy.value = false
  }
}

/** Turns the sync icon twice: slow to start, fast, then slow to stop. */
function spin(event: MouseEvent) {
  const icon = (event.currentTarget as HTMLElement).querySelector(".sync-icon")
  if (!icon) return
  icon.classList.remove("spinning")
  // Reading the layout restarts the animation when the button is pressed again.
  void icon.getBoundingClientRect()
  icon.classList.add("spinning")
}
</script>

<template>
  <PageHeader :title="m.sources">
    <p v-if="!loading && !error && status" class="source-summary">{{ m.sourceSummary(sources.length, status.tracks, status.albums) }}</p>
    <p v-else-if="loading" class="source-summary"><Skeleton /></p>
    <template #actions>
      <Button variant="outline" @click="edit()"><Plus aria-hidden="true" /> {{ m.addSource }}</Button>
      <Button :disabled="!sources.length || syncBusy || !!activeJob" @click="spin($event); sync()"><RefreshCw class="sync-icon" aria-hidden="true" /> {{ m.syncAll }}</Button>
    </template>
  </PageHeader>

  <PageNotice v-if="status?.settings.cookies_rejected_at">{{ m.cookiesRejectedNotice }}
    <template #action><Button as-child variant="outline" size="sm"><RouterLink to="/settings#cookies">{{ m.replaceCookiesLink }}</RouterLink></Button></template>
  </PageNotice>

  <section v-if="sources.length" class="sync-strip" aria-labelledby="last-job-title">
    <h2 id="last-job-title" class="sr-only">{{ m.latestJob }}</h2>
    <JobDetails v-if="latestJob" :job="latestJob" :title="jobTitle(latestJob, sources)">
      <template #aside><RouterLink to="/jobs" class="text-link">{{ m.viewActivity }}</RouterLink></template>
    </JobDetails>
    <template v-else>
      <p class="activity-empty">{{ m.noLatestJob }}</p>
      <RouterLink to="/jobs" class="text-link">{{ m.viewActivity }}</RouterLink>
    </template>
  </section>

  <section aria-labelledby="source-list-title">
    <h2 id="source-list-title" class="sr-only">{{ m.managedSources }}</h2>
    <LoadingState v-if="loading" kind="tiles" :count="6" :label="m.sourcesLoading" />
    <ul v-else-if="sources.length" class="source-grid">
      <li v-for="source in sources" :key="source.id" class="source-tile">
        <component :is="source.kind === 'track' ? 'div' : 'RouterLink'" :to="source.kind === 'track' ? undefined : `/sources/${source.id}`"
          class="source-tile-cover" tabindex="-1" aria-hidden="true">
          <CoverArt :url="source.cover_url" :collage="source.collage" :kind="source.kind === 'track' ? 'track' : 'playlist'" size="fill" />
        </component>
        <div class="source-tile-body">
          <div class="record-main">
            <strong v-if="source.kind === 'track'" class="record-title">{{ sourceName(source) }}</strong>
            <RouterLink v-else :to="`/sources/${source.id}`" class="record-title">{{ sourceName(source) }}</RouterLink>
            <span class="record-meta">{{ m.sourceDetails(source.kind, source.tracks, source.missing) }}</span>
          </div>
          <div class="item-actions">
            <Button variant="ghost" size="icon" :disabled="syncBusy || !!activeJob" :aria-label="m.syncSource(sourceName(source))"
              :title="m.sync" @click="spin($event); sync(source.id)"><RefreshCw class="sync-icon" aria-hidden="true" /></Button>
            <DropdownMenu>
              <DropdownMenuTrigger as-child>
                <Button variant="ghost" size="icon" :aria-label="m.moreForSource(sourceName(source))" :title="m.more"><Ellipsis aria-hidden="true" /></Button>
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem v-if="source.kind !== 'local'" @select="edit(source)"><Pencil aria-hidden="true" /> {{ m.edit }}</DropdownMenuItem>
                <DropdownMenuItem variant="destructive" @select="remove(source)"><Trash2 aria-hidden="true" /> {{ m.remove }}</DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          </div>
        </div>
      </li>
    </ul>
    <EmptyState v-else-if="!error" :title="m.noSources">
      <Button variant="outline" @click="edit()"><Plus aria-hidden="true" /> {{ m.addSource }}</Button>
    </EmptyState>
  </section>

  <SourceDialog v-model:open="editorOpen" :source="editing" @saved="report(m.sourceSaved); refresh()" />
  <ConfirmDialog v-model:open="removeOpen" :title="m.removeSourceTitle(removing ? sourceName(removing) : m.source)"
    :description="m.removeSourceDescription"
    :confirm-text="m.removeSource" :confirm="removeSource" />
</template>
