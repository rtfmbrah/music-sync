<script setup lang="ts">
import { shallowRef, watch } from "vue"
import { vUnfold } from "@/lib/unfold"

/**
 * A `<details>` that renders its body only once opened, so a long list of closed albums or
 * folders costs one summary row each. The body renders on the click that opens it, so the
 * disclosure unfolds to its full height.
 */
const props = defineProps<{ open?: boolean }>()
const shown = shallowRef(props.open ?? false)
watch(() => props.open, (value) => { if (value) shown.value = true })
</script>

<template>
  <details v-unfold :open="open" @toggle="shown ||= ($event.target as HTMLDetailsElement).open">
    <summary @click="shown = true"><slot name="summary" /></summary>
    <slot v-if="shown" />
  </details>
</template>
