<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Activity, CircleHelp, LibraryBig, ListMusic, Settings2 } from "@lucide/vue"
import { nextTick, ref, watch } from "vue"
import { useRoute } from "vue-router"
import { Button } from "@/components/ui/button"
import BrandMark from "@/components/BrandMark.vue"
import LyricsSheet from "@/components/LyricsSheet.vue"
import MessageBubble from "@/components/MessageBubble.vue"
import PageNotice from "@/components/PageNotice.vue"
import PlayerBar from "@/components/PlayerBar.vue"
import { number } from "@/lib/format"
import { provideWorkspace } from "@/lib/workspace"

const navigation = [
  { to: "/sources", text: m.sources, icon: ListMusic },
  { to: "/library", text: m.library, icon: LibraryBig },
  { to: "/jobs", text: m.activity, icon: Activity },
  { to: "/review", text: m.review, icon: CircleHelp },
  { to: "/settings", text: m.settings, icon: Settings2 },
]

const { error, pendingCandidates, refresh } = provideWorkspace()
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
        <BrandMark />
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
      <PageNotice v-if="error" tone="error" :title="m.serviceUnavailable">{{ error }}
        <template #action><Button variant="outline" size="sm" @click="refresh">{{ m.retry }}</Button></template>
      </PageNotice>
      <!-- Keyed by the route, not its parameters, so moving between sources keeps the page. -->
      <RouterView v-slot="{ Component, route }">
        <div :key="route.matched[0]?.path" class="page-view"><component :is="Component" /></div>
      </RouterView>
    </main>
    <MessageBubble />
    <PlayerBar />
    <LyricsSheet />
  </div>
</template>
