<script setup lang="ts">
import { Check, RotateCw, X } from "@lucide/vue"
import PlatformMark from "@/components/PlatformMark.vue"
import { Button } from "@/components/ui/button"
import { reducedMotion } from "@/lib/appearance"
import { m } from "@/lib/i18n"

/**
 * Each connected service side by side: its mark, its name with a tick or a cross, and one word
 * on its state. Choosing one moves to its settings further down.
 */
export interface Connection {
  id: "youtube" | "navidrome"
  name: string
  ok: boolean
  state: string
}
defineProps<{ connections: Connection[]; refreshing: boolean }>()
const emit = defineEmits<{ refresh: [] }>()

function open(id: string) {
  const section = document.getElementById(id)
  section?.scrollIntoView({ behavior: reducedMotion() ? "auto" : "smooth", block: "start" })
  section?.querySelector<HTMLElement>("h2")?.focus({ preventScroll: true })
}
</script>

<template>
  <div class="connection-overview">
    <ul :aria-label="m.connections">
      <li v-for="item in connections" :key="item.id">
        <button type="button" class="connection-item" :data-ok="item.ok || undefined" @click="open(item.id)">
          <PlatformMark :platform="item.id" class="connection-mark" />
          <span class="connection-name">
            {{ item.name }}
            <Check v-if="item.ok" class="connection-state-icon" :size="16" :stroke-width="2.25" aria-hidden="true" />
            <X v-else class="connection-state-icon" :size="16" :stroke-width="2.25" aria-hidden="true" />
          </span>
          <span class="connection-state">{{ item.state }}</span>
        </button>
      </li>
    </ul>
    <Button variant="ghost" size="icon-sm" class="connection-refresh" :aria-label="m.refreshConnections" :title="m.refreshConnections"
      :data-busy="refreshing || undefined" :disabled="refreshing" @click="emit('refresh')"><RotateCw aria-hidden="true" /></Button>
  </div>
</template>
