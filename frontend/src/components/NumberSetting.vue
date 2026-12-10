<script setup lang="ts">
import { computed, ref, watch } from "vue"
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import type { Setting } from "@/lib/api"
import { m } from "@/lib/i18n"

/**
 * A whole number that saves when the field is left or Enter is pressed. `scale` shows a value
 * stored in seconds as minutes. One the environment sets is shown, not changed.
 */
const props = withDefaults(defineProps<{ id: string; label: string; unit: string; min: number; setting: Setting<number>; scale?: number; error?: string }>(), { scale: 1, error: "" })
const emit = defineEmits<{ change: [value: number] }>()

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
const describedby = computed(() => [props.setting.env && `${props.id}-note`, problem.value && `${props.id}-error`].filter(Boolean).join(" ") || undefined)
</script>

<template>
  <Field :data-invalid="problem ? true : undefined" class="number-setting">
    <FieldLabel :for="id">{{ label }}</FieldLabel>
    <div class="number-field">
      <Input :id="id" v-model="text" type="number" inputmode="numeric" :min="min" step="1" :disabled="setting.env"
        :aria-invalid="!!problem" :aria-describedby="describedby" @change="commit" @keydown.enter.prevent="commit" />
      <span class="number-unit" aria-hidden="true">{{ unit }}</span>
    </div>
    <FieldDescription v-if="setting.env" :id="`${id}-note`">{{ m.setByEnvironment }}</FieldDescription>
    <FieldError v-if="problem" :id="`${id}-error`">{{ problem }}</FieldError>
  </Field>
</template>
