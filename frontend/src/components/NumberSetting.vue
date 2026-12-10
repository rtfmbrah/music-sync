<script setup lang="ts">
import { computed, ref, useTemplateRef, watch } from "vue"
import EnvBadge from "@/components/EnvBadge.vue"
import type { Setting } from "@/lib/api"
import { m } from "@/lib/i18n"

/**
 * A whole number shown as a counter, one cell of a `.number-strip`. It saves when the field is
 * left or Enter is pressed. `scale` shows a value stored in seconds as minutes. One the
 * environment sets is shown, locked, with a badge.
 */
const props = withDefaults(defineProps<{ id: string; label: string; unit: string; min: number; setting: Setting<number>; scale?: number; error?: string }>(), { scale: 1, error: "" })
const emit = defineEmits<{ change: [value: number] }>()

const input = useTemplateRef<HTMLInputElement>("input")
const shown = computed(() => Math.round(props.setting.value / props.scale))
const text = ref(String(shown.value))
const local = ref("")
watch(shown, (value) => { text.value = String(value) })

function commit() {
  const value = Number(text.value)
  if (!Number.isInteger(value) || value < props.min) {
    local.value = m.atLeast(props.min, props.unit)
    return
  }
  local.value = ""
  if (value !== shown.value) emit("change", value * props.scale)
}
const problem = computed(() => local.value || props.error)
const describedby = computed(() => [props.setting.env && `${props.id}-env`, problem.value && `${props.id}-error`].filter(Boolean).join(" ") || undefined)
</script>

<template>
  <div class="number-setting" :data-invalid="problem ? true : undefined" :data-env="setting.env || undefined" @click="input?.focus()">
    <label :for="id" class="number-label">{{ label }}</label>
    <div class="number-value">
      <input :id="id" ref="input" v-model="text" class="number-input" :style="{ '--digits': Math.max(String(text).length, 1) }" type="number" inputmode="numeric" :min="min" step="1"
        :disabled="setting.env" :aria-invalid="!!problem" :aria-describedby="describedby" @change="commit" @keydown.enter.prevent="commit" />
      <span class="number-unit" aria-hidden="true">{{ unit }}</span>
    </div>
    <EnvBadge v-if="setting.env" :id="`${id}-env`" />
    <p v-if="problem" :id="`${id}-error`" class="setting-error" role="alert">{{ problem }}</p>
  </div>
</template>
