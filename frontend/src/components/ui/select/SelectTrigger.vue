<script setup lang="ts">
import type { SelectTriggerProps } from "reka-ui"
import type { HTMLAttributes } from "vue"
import { ChevronDown } from "@lucide/vue"
import { reactiveOmit } from "@vueuse/core"
import { cn } from "cn"
import { SelectIcon, SelectTrigger, useForwardProps } from "reka-ui"

const props = defineProps<SelectTriggerProps & { class?: HTMLAttributes["class"] }>()
const forwarded = useForwardProps(reactiveOmit(props, "class"))
</script>

<template>
  <SelectTrigger
    data-slot="select-trigger"
    v-bind="forwarded"
    :class="cn('border-input dark:bg-input/30 data-[placeholder]:text-muted-foreground flex h-9 w-fit items-center justify-between gap-2 rounded-md border bg-transparent ps-3 pe-2.5 text-sm whitespace-nowrap shadow-xs transition-[color,box-shadow,background-color] outline-none hover:bg-accent/50 focus-visible:border-ring focus-visible:ring-ring/50 focus-visible:ring-3 disabled:pointer-events-none disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:shrink-0', props.class)"
  >
    <slot />
    <SelectIcon as-child><ChevronDown class="text-muted-foreground size-4 transition-transform duration-200 [[data-state=open]>&]:rotate-180" aria-hidden="true" /></SelectIcon>
  </SelectTrigger>
</template>
