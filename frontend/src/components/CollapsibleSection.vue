<script setup lang="ts">
import { ChevronRight } from "@lucide/vue"
import { useStorage } from "@vueuse/core"
import { useId } from "vue"

/** A page section whose heading folds it away; the choice is kept for the next visit. */
const props = defineProps<{ title: string; count?: number; storageKey: string }>()
const open = useStorage(`music-sync.section.${props.storageKey}`, true)
const id = useId()
</script>

<template>
  <section class="activity-section collapsible-section" :data-open="open || undefined" :aria-labelledby="`${id}-title`">
    <h2 class="section-title">
      <button type="button" class="section-toggle" :aria-expanded="open" :aria-controls="`${id}-body`" @click="open = !open">
        <ChevronRight class="section-chevron" :size="16" aria-hidden="true" />
        <span :id="`${id}-title`">{{ title }}</span>
        <span v-if="count != null" class="section-count">{{ count }}</span>
      </button>
    </h2>
    <div :id="`${id}-body`" class="section-body" :inert="!open || undefined">
      <div class="section-body-inner"><slot /></div>
    </div>
  </section>
</template>
