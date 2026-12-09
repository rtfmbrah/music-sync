<script setup lang="ts">
import type { HTMLAttributes } from "vue"
import { ChevronDown } from "@lucide/vue"
import { cn } from "cn"

/** The browser's own select, styled like Input; phones open their native picker. */
defineOptions({ inheritAttrs: false })
const props = defineProps<{ class?: HTMLAttributes["class"] }>()
const model = defineModel<string>()
</script>

<template>
  <div data-slot="native-select-wrapper" :class="cn('relative w-fit', props.class)">
    <select
      v-model="model"
      data-slot="native-select"
      v-bind="$attrs"
      class="border-input dark:bg-input/30 h-9 w-full min-w-0 appearance-none rounded-md border bg-transparent ps-3 pe-8 text-base shadow-xs transition-[color,box-shadow] outline-none disabled:pointer-events-none disabled:opacity-50 md:text-sm focus-visible:border-ring focus-visible:ring-ring/50 focus-visible:ring-3"
    >
      <slot />
    </select>
    <ChevronDown class="text-muted-foreground pointer-events-none absolute end-2.5 top-1/2 size-4 -translate-y-1/2" aria-hidden="true" />
  </div>
</template>
