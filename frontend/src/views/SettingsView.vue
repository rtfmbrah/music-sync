<script setup lang="ts">
import { m } from "@/lib/i18n"
import { RotateCw } from "@lucide/vue"
import { computed, ref } from "vue"
import { useRoute } from "vue-router"
import AppearanceSettings from "@/components/AppearanceSettings.vue"
import ConnectionSettings from "@/components/ConnectionSettings.vue"
import LibrarySettings from "@/components/LibrarySettings.vue"
import PageHeader from "@/components/PageHeader.vue"
import PageTabs from "@/components/PageTabs.vue"
import SyncSettings from "@/components/SyncSettings.vue"
import { Button } from "@/components/ui/button"
import { useWorkspace } from "@/lib/workspace"

// Settings in four tabs, each at its own address so a link can open the one it needs.
const tabs = [
  { id: "sync", to: "/settings/sync", text: m.syncTab },
  { id: "connections", to: "/settings/connections", text: m.connections },
  { id: "library", to: "/settings/library", text: m.library },
  { id: "appearance", to: "/settings/appearance", text: m.appearance },
] as const

const route = useRoute()
const tab = computed(() => tabs.find(item => item.id === route.params.tab)?.id ?? "sync")

const { refresh } = useWorkspace()
const checking = ref(false)
async function check() {
  checking.value = true
  try { await refresh() } finally { checking.value = false }
}
</script>

<template>
  <PageHeader :title="m.settings" class="settings-header">
    <template v-if="tab === 'connections'" #actions>
      <Button variant="outline" :disabled="checking" @click="check"><RotateCw aria-hidden="true" /> {{ checking ? m.checking : m.refreshStatus }}</Button>
    </template>
  </PageHeader>
  <PageTabs class="settings-header" :tabs="tabs" :current="tab" :label="m.settingsSections" />
  <div :key="tab" class="tab-view">
    <SyncSettings v-if="tab === 'sync'" />
    <ConnectionSettings v-else-if="tab === 'connections'" />
    <LibrarySettings v-else-if="tab === 'library'" />
    <div v-else class="settings-section">
      <p class="page-description">{{ m.appearanceDescription }}</p>
      <AppearanceSettings />
    </div>
  </div>
</template>
