<script setup lang="ts">
import CoverArt from "@/components/CoverArt.vue"

// One playlist row. Both playlist columns use it, so rows line up at the same height:
// titles stay on one line and the full title remains available to pointer and screen reader.
// `index` replaces the number, for a drag handle; `meta` sits after the title.
defineProps<{ position: number; title: string; cover?: string | null }>()
</script>

<template>
  <li class="track-row">
    <span class="track-index" aria-hidden="true"><slot name="index">{{ position }}</slot></span>
    <CoverArt :url="cover" kind="track" size="track" />
    <span class="track-title" :title="title">{{ title }}</span>
    <slot name="meta" />
    <span v-if="$slots.actions" class="item-actions"><slot name="actions" /></span>
  </li>
</template>
