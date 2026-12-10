<script setup lang="ts">
import { computed, nextTick, shallowRef, watch } from "vue"
import { m } from "@/lib/i18n"

/**
 * A span of time typed like a kitchen timer: digits come in from the right, so 1 then 5 reads
 * 15 minutes and 1 3 0 reads 1 hour 30 minutes. Backspace takes the last digit off again.
 * Hours and minutes past their range are carried into days and hours when the field is left.
 */
const model = defineModel<number>({ required: true })
const props = defineProps<{ id: string; label: string; invalid?: boolean; describedby?: string }>()

const size = 6
const units = [
  { key: "days", short: m.durationUnits.days },
  { key: "hours", short: m.durationUnits.hours },
  { key: "minutes", short: m.durationUnits.minutes },
] as const

function digitsOf(total: number) {
  const days = Math.min(99, Math.floor(total / 1440))
  return [days, Math.floor(total % 1440 / 60), total % 60].map(part => String(part).padStart(2, "0")).join("")
}
function minutesOf(text: string) {
  return Number(text.slice(0, 2)) * 1440 + Number(text.slice(2, 4)) * 60 + Number(text.slice(4))
}

const digits = shallowRef(digitsOf(model.value))
watch(model, (value) => { if (minutesOf(digits.value) !== value) digits.value = digitsOf(value) })

// Leading zeros are not typed yet; they stay quiet until a digit reaches them.
const typed = computed(() => digits.value.replace(/^0+/, "").length)
const groups = computed(() => units.map((unit, index) => ({
  ...unit,
  digits: [...digits.value.slice(index * 2, index * 2 + 2)].map((digit, offset) => ({ digit, typed: index * 2 + offset >= size - typed.value })),
})))
const spoken = computed(() => {
  const total = minutesOf(digits.value)
  return m.durationWords(Math.floor(total / 1440), Math.floor(total % 1440 / 60), total % 60)
})

function set(text: string) {
  digits.value = text
  model.value = minutesOf(text)
}

function input(event: InputEvent) {
  event.preventDefault()
  const field = event.target as HTMLInputElement
  // A selection over the whole field is replaced, as in any text field.
  const all = field.selectionStart === 0 && field.selectionEnd === field.value.length
  if (event.inputType.startsWith("insert")) {
    const added = (event.data ?? event.dataTransfer?.getData("text/plain") ?? "").replace(/\D/g, "")
    if (!added) return
    const start = all ? "" : digits.value.replace(/^0+/, "")
    set((start + added).slice(0, size).padStart(size, "0"))
  } else if (event.inputType.startsWith("delete")) {
    set(all || event.inputType !== "deleteContentBackward" ? "0".repeat(size) : `0${digits.value.slice(0, -1)}`)
  }
  void nextTick(() => field.setSelectionRange(size, size))
}

function leave() {
  digits.value = digitsOf(model.value)
}
</script>

<template>
  <div class="duration-field" :data-invalid="props.invalid || undefined">
    <input :id="id" class="duration-input" :value="digits" type="text" inputmode="numeric" autocomplete="off" spellcheck="false"
      :aria-label="label" :aria-invalid="props.invalid || undefined" :aria-describedby="[`${id}-spoken`, describedby].filter(Boolean).join(' ')"
      @beforeinput="input" @focus="($event.target as HTMLInputElement).setSelectionRange(size, size)" @blur="leave" />
    <span class="duration-display" aria-hidden="true">
      <span v-for="group in groups" :key="group.key" class="duration-group">
        <span v-for="(item, index) in group.digits" :key="index" class="duration-digit" :data-typed="item.typed || undefined">{{ item.digit }}</span>
        <span class="duration-unit">{{ group.short }}</span>
      </span>
    </span>
    <span :id="`${id}-spoken`" class="sr-only">{{ spoken }}</span>
  </div>
</template>
