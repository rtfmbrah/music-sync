<script setup lang="ts">
import { computed, shallowRef } from "vue"
import { cronFieldHints, cronFieldNames, describeCron, fieldAt } from "@/lib/cron"
import { m } from "@/lib/i18n"

/**
 * A cron expression with its reading in words above it, as crontab.guru shows one. While the
 * caret is in the field, the part it stands in is named below with the values it takes.
 */
const model = defineModel<string>({ required: true })
const props = defineProps<{ id: string; invalid?: boolean; describedby?: string }>()

const reading = computed(() => describeCron(model.value))
const active = shallowRef<number>()

function follow(event: Event) {
  const field = event.target as HTMLInputElement
  active.value = fieldAt(field.value, field.selectionStart ?? field.value.length)
}
</script>

<template>
  <div class="cron-field" :data-invalid="props.invalid || undefined">
    <p :id="`${id}-reading`" class="cron-reading" :data-empty="!reading || undefined">{{ reading ?? m.cronIncomplete }}</p>
    <input :id="id" v-model="model" class="cron-input" type="text" autocomplete="off" spellcheck="false" autocapitalize="off"
      :aria-label="m.cronExpression" :aria-invalid="props.invalid || undefined"
      :aria-describedby="[`${id}-reading`, describedby].filter(Boolean).join(' ')"
      @focus="follow" @click="follow" @keyup="follow" @input="follow" @blur="active = undefined" />
    <ol class="cron-parts" aria-hidden="true">
      <li v-for="(name, index) in cronFieldNames" :key="name" :data-active="active === index || undefined">{{ name }}</li>
    </ol>
    <p class="cron-hint">{{ active === undefined ? m.cronHelp : cronFieldHints[active] }}</p>
  </div>
</template>
