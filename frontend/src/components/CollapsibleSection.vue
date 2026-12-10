<script setup lang="ts">
import { ChevronRight } from "@lucide/vue"
import { useStorage } from "@vueuse/core"
import { ref, useId, watch } from "vue"

/** A page section whose heading folds it away; the choice is kept for the next visit, unless
 * the section must `reveal` what the owner was sent to. A `lazy`
 * section renders its content only once it is first opened. Actions sit beside the heading and
 * stay reachable while the section is folded. */
const props = withDefaults(defineProps<{ title: string; count?: number; storageKey: string; initiallyOpen?: boolean; lazy?: boolean; reveal?: boolean }>(),
  { initiallyOpen: true })
const open = useStorage(`music-sync.section.${props.storageKey}`, props.initiallyOpen)
// A section holding something the owner was sent to opens, whatever was chosen before.
if (props.reveal) open.value = true
const rendered = ref(!props.lazy || open.value)
watch(open, (value) => { if (value) rendered.value = true })
const id = useId()
</script>

<template>
  <section class="activity-section collapsible-section" :data-open="open || undefined" :aria-labelledby="`${id}-title`">
    <div class="section-heading">
      <h2 class="section-title">
        <button type="button" class="section-toggle" :aria-expanded="open" :aria-controls="`${id}-body`" @click="open = !open">
          <ChevronRight class="section-chevron" :size="16" aria-hidden="true" />
          <span :id="`${id}-title`">{{ title }}</span>
          <span v-if="count != null" class="section-count">{{ count }}</span>
        </button>
      </h2>
      <div v-if="$slots.actions" class="section-actions"><slot name="actions" /></div>
    </div>
    <div :id="`${id}-body`" class="section-body" :inert="!open || undefined">
      <div class="section-body-inner"><slot v-if="rendered" /></div>
    </div>
  </section>
</template>
