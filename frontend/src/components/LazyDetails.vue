<script setup lang="ts">
import { shallowRef, watch } from "vue"

/**
 * A `<details>` that renders its body only while open, so a long list of closed albums or
 * folders costs one summary row each.
 */
const props = defineProps<{ open?: boolean }>()
const shown = shallowRef(props.open ?? false)
watch(() => props.open, (value) => { if (value) shown.value = true })
</script>

<template>
  <details :open="open" @toggle="shown = ($event.target as HTMLDetailsElement).open">
    <summary><slot name="summary" /></summary>
    <slot v-if="shown" />
  </details>
</template>
