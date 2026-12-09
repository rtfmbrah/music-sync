<script setup lang="ts">
import type { HTMLAttributes } from "vue"
import { cn } from "cn"

/** A placeholder block in the shape of content that is still loading. */
const props = defineProps<{ class?: HTMLAttributes["class"] }>()
</script>

<template>
  <div data-slot="skeleton" aria-hidden="true" :class="cn('skeleton', props.class)" />
</template>
