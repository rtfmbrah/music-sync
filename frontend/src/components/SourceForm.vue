<script setup lang="ts">
import { m } from "@/lib/i18n"
import { useForm } from "vee-validate"
import { computed, ref, useId, watch } from "vue"
import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { api, type Source } from "@/lib/api"
import { linkKind, sourceError } from "@/lib/format"
import { messageOf } from "@/lib/workspace"

// A source's YouTube link, which says whether it is a playlist or a single track, and an optional
// name. Adds a source, or saves the one given, together with whether the schedule syncs it.
// The slot holds the buttons that sit beside Save.
const props = defineProps<{ source?: Source }>()
const emit = defineEmits<{ saved: [kind: Source["kind"]] }>()
defineSlots<{ default?: (props: { busy: boolean }) => unknown }>()
const error = ref("")
const id = useId()

interface FormValues { url: string; name: string; scheduled: boolean }
const initial = () => ({ url: props.source?.url ?? "", name: props.source?.name ?? "", scheduled: !props.source?.manual_only })
const { errors, values, meta, defineField, handleSubmit, resetForm, isSubmitting } = useForm<FormValues>({
  initialValues: initial(),
  validationSchema: { url: (value: string) => sourceError(value, linkKind(value) ?? "playlist") },
})
const [url, urlAttributes] = defineField("url")
const [name, nameAttributes] = defineField("name")
const [scheduled] = defineField("scheduled")
const kind = computed(() => linkKind(values.url))
// A source that is open keeps what the owner typed when a sync refreshes it.
watch(() => props.source?.id, () => { error.value = ""; resetForm({ values: initial() }) })
const unchanged = computed(() => !!props.source && !meta.value.dirty)

const submit = handleSubmit(async (form) => {
  error.value = ""
  try {
    const saved = linkKind(form.url) ?? "playlist"
    await api.saveSource({ url: form.url.trim(), name: form.name.trim() || null, manual_only: !form.scheduled }, props.source?.id)
    resetForm({ values: { ...form, url: form.url.trim(), name: form.name.trim() } })
    emit("saved", saved)
  } catch (problem) {
    error.value = messageOf(problem)
  }
}, () => document.getElementById(`${id}-url`)?.focus())

defineExpose({ reset: () => { error.value = ""; resetForm({ values: initial() }) }, busy: isSubmitting })
</script>

<template>
  <form class="source-form" novalidate @submit="submit">
    <FieldGroup>
      <Field :data-invalid="errors.url ? true : undefined">
        <FieldLabel :for="`${id}-url`">{{ m.youtubeUrl }}</FieldLabel>
        <Input :id="`${id}-url`" v-model="url" name="youtube-url" v-bind="urlAttributes" type="url" autocomplete="off"
          :spellcheck="false" placeholder="https://music.youtube.com/…" required
          :aria-invalid="!!errors.url" :aria-describedby="errors.url ? `${id}-url-error` : undefined" />
        <FieldError v-if="errors.url" :id="`${id}-url-error`">{{ errors.url }}</FieldError>
        <FieldDescription v-else-if="kind" :id="`${id}-url-kind`" role="status">{{ kind === "track" ? m.readsAsTrack : m.readsAsPlaylist }}</FieldDescription>
      </Field>
      <Field>
        <FieldLabel :for="`${id}-name`">{{ m.optionalName }}</FieldLabel>
        <Input :id="`${id}-name`" v-model="name" v-bind="nameAttributes" name="name" autocomplete="off" />
      </Field>
      <label v-if="source" class="checkbox-label"><input v-model="scheduled" type="checkbox" name="scheduled" /> {{ m.includeInSchedule }}</label>
    </FieldGroup>
    <FieldError v-if="error">{{ error }}</FieldError>
    <div class="source-form-actions">
      <slot :busy="isSubmitting" />
      <Button type="submit" :disabled="isSubmitting || unchanged">{{ isSubmitting ? m.saving : source ? m.save : m.addSource }}</Button>
    </div>
  </form>
</template>
