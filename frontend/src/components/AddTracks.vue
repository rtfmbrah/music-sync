<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Link, Plus } from "@lucide/vue"
import { useForm } from "vee-validate"
import LibraryPicker from "@/components/LibraryPicker.vue"
import { Button } from "@/components/ui/button"
import { FieldError } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import type { Asset } from "@/lib/api"
import { videoId } from "@/lib/format"

// The row under a playlist that adds tracks: several from the library at once, or one by its
// YouTube link. `present` names the tracks the playlist already holds.
defineProps<{ assets: Asset[]; present: ReadonlySet<string>; disabled?: boolean }>()
const emit = defineEmits<{ add: [trackIds: string[]] }>()

const { defineField, errors, handleSubmit, resetForm } = useForm({
  initialValues: { reference: "" },
  validationSchema: { reference: (value: string) => !!videoId(value) || m.validTrackLink },
})
const [reference, attributes] = defineField("reference")

const addLink = handleSubmit(({ reference: input }) => {
  const id = videoId(input)
  if (id) {
    emit("add", [id])
    resetForm()
  }
})
</script>

<template>
  <div class="add-tracks">
    <LibraryPicker v-if="assets.length" :assets="assets" :present="present" :disabled="disabled" @add="emit('add', $event)" />
    <form class="add-link" novalidate @submit="addLink">
      <label for="playlist-track" class="sr-only">{{ m.youtubeTrack }}</label>
      <div class="add-link-field" :data-invalid="errors.reference ? true : undefined">
        <Link class="add-link-icon" :size="16" aria-hidden="true" />
        <Input id="playlist-track" v-model="reference" v-bind="attributes" autocomplete="off" name="youtube-track"
          :placeholder="m.youtubeTrackPlaceholder" :disabled="disabled" :spellcheck="false"
          :aria-invalid="!!errors.reference" :aria-describedby="errors.reference ? 'playlist-track-error' : undefined" />
      </div>
      <Button type="submit" variant="outline" :disabled="disabled"><Plus aria-hidden="true" /> {{ m.add }}</Button>
      <FieldError v-if="errors.reference" id="playlist-track-error" class="add-link-error">{{ errors.reference }}</FieldError>
    </form>
  </div>
</template>
