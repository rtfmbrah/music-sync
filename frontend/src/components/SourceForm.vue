<script setup lang="ts">
import { m } from "@/lib/i18n"
import { useForm } from "vee-validate"
import { computed, ref, useId, watch } from "vue"
import { Button } from "@/components/ui/button"
import { Field, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { api, type Source } from "@/lib/api"
import { sourceError } from "@/lib/format"
import { messageOf } from "@/lib/workspace"

// What a source is: a YouTube playlist or a single track, its link and an optional name. Adds a
// source, or saves the one given. The slot holds the buttons that sit beside Save.
const props = defineProps<{ source?: Source }>()
const emit = defineEmits<{ saved: [kind: Source["kind"]] }>()
defineSlots<{ default?: (props: { busy: boolean }) => unknown }>()
const error = ref("")
const id = useId()

interface FormValues { kind: Source["kind"]; url: string; name: string }
const initial = () => ({ kind: props.source?.kind ?? "playlist", url: props.source?.url ?? "", name: props.source?.name ?? "" })
const { errors, values, meta, defineField, handleSubmit, resetForm, setFieldValue, isSubmitting } = useForm<FormValues>({
  initialValues: initial(),
  validationSchema: { url: (value: string) => sourceError(value, values.kind) },
})
const [url, urlAttributes] = defineField("url")
const [name, nameAttributes] = defineField("name")
// A source that is open keeps what the owner typed when a sync refreshes it.
watch(() => props.source?.id, () => { error.value = ""; resetForm({ values: initial() }) })
const unchanged = computed(() => !!props.source && !meta.value.dirty)

const submit = handleSubmit(async (form) => {
  error.value = ""
  try {
    await api.saveSource({ kind: form.kind, url: form.url.trim(), name: form.name.trim() || null }, props.source?.id)
    resetForm({ values: { ...form, url: form.url.trim(), name: form.name.trim() } })
    emit("saved", form.kind)
  } catch (problem) {
    error.value = messageOf(problem)
  }
}, () => document.getElementById(`${id}-url`)?.focus())

defineExpose({ reset: () => { error.value = ""; resetForm({ values: initial() }) }, busy: isSubmitting })
</script>

<template>
  <form class="source-form" novalidate @submit="submit">
    <FieldGroup>
      <Field>
        <FieldLabel :id="`${id}-kind`">{{ m.sourceKind }}</FieldLabel>
        <ToggleGroup :model-value="values.kind" type="single" variant="outline" :aria-labelledby="`${id}-kind`" class="w-fit"
          @update:model-value="kind => { if (kind === 'playlist' || kind === 'track') setFieldValue('kind', kind) }">
          <ToggleGroupItem value="playlist" :aria-label="m.playlist">{{ m.playlist }}</ToggleGroupItem>
          <ToggleGroupItem value="track" :aria-label="m.singleTrack">{{ m.singleTrack }}</ToggleGroupItem>
        </ToggleGroup>
      </Field>
      <Field :data-invalid="errors.url ? true : undefined">
        <FieldLabel :for="`${id}-url`">{{ m.youtubeUrl }}</FieldLabel>
        <Input :id="`${id}-url`" v-model="url" name="youtube-url" v-bind="urlAttributes" type="url" autocomplete="off"
          :spellcheck="false" placeholder="https://music.youtube.com/…" required
          :aria-invalid="!!errors.url" :aria-describedby="errors.url ? `${id}-url-error` : undefined" />
        <FieldError v-if="errors.url" :id="`${id}-url-error`">{{ errors.url }}</FieldError>
      </Field>
      <Field>
        <FieldLabel :for="`${id}-name`">{{ m.optionalName }}</FieldLabel>
        <Input :id="`${id}-name`" v-model="name" v-bind="nameAttributes" name="name" autocomplete="off" />
      </Field>
    </FieldGroup>
    <FieldError v-if="error">{{ error }}</FieldError>
    <div class="source-form-actions">
      <slot :busy="isSubmitting" />
      <Button type="submit" :disabled="isSubmitting || unchanged">{{ isSubmitting ? m.saving : source ? m.save : m.addSource }}</Button>
    </div>
  </form>
</template>
