<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Activity, AudioLines, CircleHelp, FolderInput, LibraryBig, ListMusic, Settings2, TriangleAlert, X } from "@lucide/vue"
import { nextTick, ref, watch } from "vue"
import { useRoute } from "vue-router"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import LyricsSheet from "@/components/LyricsSheet.vue"
import PlayerBar from "@/components/PlayerBar.vue"
import { number } from "@/lib/format"
import { provideWorkspace } from "@/lib/workspace"

const navigation = [
  { to: "/sources", text: m.sources, icon: ListMusic },
  { to: "/library", text: m.library, icon: LibraryBig },
  { to: "/import", text: m.import, icon: FolderInput },
  { to: "/jobs", text: m.activity, icon: Activity },
  { to: "/review", text: m.review, icon: CircleHelp },
  { to: "/settings", text: m.settings, icon: Settings2 },
]

const { error, message, pendingCandidates, report, refresh } = provideWorkspace()
const route = useRoute()
const main = ref<HTMLElement>()

watch(() => route.path, async (path, previous) => {
  if (previous && path !== previous) {
    await nextTick()
    main.value?.focus({ preventScroll: true })
  }
})
</script>

<template>
  <a class="skip-link" href="#" @click.prevent="main?.focus()">{{ m.skipLink }}</a>
  <div class="app-shell">
    <aside class="rail" :aria-label="m.workspace">
      <RouterLink class="brand" to="/sources" :aria-label="m.brandLabel">
        <AudioLines :size="20" :stroke-width="2" aria-hidden="true" />
        Music Sync
      </RouterLink>
      <nav class="rail-nav" :aria-label="m.navigation">
        <RouterLink v-for="item in navigation" :key="item.to" :to="item.to" class="rail-link"
          :data-active="route.path === item.to || route.path.startsWith(`${item.to}/`)"
          :aria-current="route.path === item.to || route.path.startsWith(`${item.to}/`) ? 'page' : undefined">
          <component :is="item.icon" :size="18" :stroke-width="1.7" aria-hidden="true" />
          <span>{{ item.text }}</span>
          <span v-if="item.to === '/review' && pendingCandidates.length" class="nav-count"
            :aria-label="m.pendingSuggestions(pendingCandidates.length)">{{ number(pendingCandidates.length) }}</span>
        </RouterLink>
      </nav>
    </aside>
    <main id="main-content" ref="main" class="workspace" tabindex="-1">
      <Transition name="message">
        <div v-if="message" class="success-note" role="status">
          <span>{{ message }}</span>
          <Button size="icon-sm" variant="ghost" :aria-label="m.dismissMessage" @click="report('')"><X aria-hidden="true" /></Button>
        </div>
      </Transition>
      <Alert v-if="error" variant="destructive" class="mb-6" role="alert">
        <TriangleAlert aria-hidden="true" />
        <AlertTitle>{{ m.serviceUnavailable }}</AlertTitle>
        <AlertDescription>
          <span>{{ error }}</span>
          <Button class="mt-2" variant="outline" size="sm" @click="refresh">{{ m.retry }}</Button>
        </AlertDescription>
      </Alert>
      <RouterView />
    </main>
    <PlayerBar />
    <LyricsSheet />
  </div>
</template>
