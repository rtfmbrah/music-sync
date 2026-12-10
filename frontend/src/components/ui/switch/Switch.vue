<script setup lang="ts">
import type { SwitchRootEmits, SwitchRootProps } from "reka-ui"
import type { HTMLAttributes } from "vue"
import { reactiveOmit } from "@vueuse/core"
import { SwitchRoot, SwitchThumb, useForwardPropsEmits } from "reka-ui"
import { cn } from "cn"

// An on/off switch for a setting that applies at once, on reka-ui's switch.
const props = defineProps<SwitchRootProps & { class?: HTMLAttributes["class"] }>()
const emits = defineEmits<SwitchRootEmits>()
const forwarded = useForwardPropsEmits(reactiveOmit(props, "class"), emits)
</script>

<template>
  <SwitchRoot data-slot="switch" v-bind="forwarded" :class="cn('switch', props.class)">
    <SwitchThumb data-slot="switch-thumb" class="switch-thumb" />
  </SwitchRoot>
</template>
