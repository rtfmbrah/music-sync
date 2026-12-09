<script setup lang="ts">
import { computed } from "vue"
import { Skeleton } from "@/components/ui/skeleton"

/**
 * Placeholders in the shape of the content a page is loading, so it does not jump when the
 * data arrives. The label is for screen readers; the shapes are hidden from them.
 */
const props = withDefaults(defineProps<{
  label: string
  kind?: "records" | "tracks" | "tiles" | "lines" | "playlist"
  count?: number
}>(), { kind: "records", count: 6 })

// Fixed widths that differ from row to row, so the placeholders read as text, not as bars.
const widths = [64, 46, 72, 53, 38, 67, 58, 44, 70, 50]
const items = computed(() => Array.from({ length: props.count }, (_, index) => ({
  title: `${widths[index % widths.length]}%`,
  meta: `${widths[(index + 3) % widths.length] * 0.6}%`,
})))
</script>

<template>
  <div class="loading-state" role="status" aria-busy="true" :data-kind="kind">
    <span class="sr-only">{{ label }}</span>
    <ul v-if="kind === 'tiles'" class="source-grid">
      <li v-for="(item, index) in items" :key="index" class="source-tile">
        <Skeleton class="skeleton-cover" />
        <Skeleton class="skeleton-line" :style="{ width: item.title }" />
        <Skeleton class="skeleton-line skeleton-meta" :style="{ width: item.meta }" />
      </li>
    </ul>
    <ul v-else-if="kind === 'lines'" class="skeleton-lines">
      <li v-for="(item, index) in items" :key="index"><Skeleton class="skeleton-line" :style="{ width: item.title }" /></li>
    </ul>
    <template v-else-if="kind === 'playlist'">
      <div class="playlist-identity">
        <Skeleton class="skeleton-header" />
        <div class="record-main"><Skeleton class="skeleton-line" style="width: 7rem" /><Skeleton class="skeleton-line skeleton-meta" style="width: 11rem" /></div>
      </div>
      <div class="playlist-columns">
        <ul v-for="column in 2" :key="column" class="record-list" data-kind="tracks">
          <li v-for="(item, index) in items" :key="index" class="skeleton-row">
            <Skeleton class="skeleton-thumb" />
            <div class="record-main"><Skeleton class="skeleton-line" :style="{ width: item.title }" /></div>
          </li>
        </ul>
      </div>
    </template>
    <ul v-else class="record-list" :data-kind="kind">
      <li v-for="(item, index) in items" :key="index" class="skeleton-row">
        <Skeleton class="skeleton-thumb" />
        <div class="record-main">
          <Skeleton class="skeleton-line" :style="{ width: item.title }" />
          <Skeleton v-if="kind === 'records'" class="skeleton-line skeleton-meta" :style="{ width: item.meta }" />
        </div>
      </li>
    </ul>
  </div>
</template>
