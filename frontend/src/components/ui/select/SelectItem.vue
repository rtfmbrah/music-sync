<script setup lang="ts">
import type { SelectItemProps } from "reka-ui"
import type { HTMLAttributes } from "vue"
import { Check } from "@lucide/vue"
import { reactiveOmit } from "@vueuse/core"
import { cn } from "cn"
import { SelectItem, SelectItemIndicator, SelectItemText, useForwardProps } from "reka-ui"

const props = defineProps<SelectItemProps & { class?: HTMLAttributes["class"] }>()
const forwarded = useForwardProps(reactiveOmit(props, "class"))
</script>

<template>
  <SelectItem
    data-slot="select-item"
    v-bind="forwarded"
    :class="cn('focus:bg-accent focus:text-accent-foreground relative flex w-full cursor-default items-center gap-2 rounded-sm py-1.5 ps-2 pe-8 text-sm outline-hidden select-none data-[disabled]:pointer-events-none data-[disabled]:opacity-50', props.class)"
  >
    <SelectItemText><slot /></SelectItemText>
    <span class="absolute end-2 flex size-3.5 items-center justify-center">
      <SelectItemIndicator><Check class="size-4" aria-hidden="true" /></SelectItemIndicator>
    </span>
  </SelectItem>
</template>
