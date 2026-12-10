<script setup lang="ts">
import { m } from "@/lib/i18n"
import { useTemplateRef, watch } from "vue"
import SourceForm from "@/components/SourceForm.vue"
import { Button } from "@/components/ui/button"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"

// Adds a source. Existing sources are edited on their own page.
const open = defineModel<boolean>("open", { required: true })
const emit = defineEmits<{ saved: [] }>()
const form = useTemplateRef<InstanceType<typeof SourceForm>>("form")
let returnFocus: HTMLElement | null = null

watch(open, (value) => {
  if (value) {
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
    form.value?.reset()
  }
})

function restoreFocus(event: Event) {
  if (returnFocus?.isConnected) {
    event.preventDefault()
    returnFocus.focus()
  }
}

function setOpen(value: boolean) {
  if (!form.value?.busy)
    open.value = value
}

function saved() {
  open.value = false
  emit("saved")
}
</script>

<template>
  <Dialog :open="open" @update:open="setOpen">
    <DialogContent class="max-h-[calc(100dvh-2rem)] overflow-y-auto" :aria-describedby="undefined" @close-auto-focus="restoreFocus">
      <DialogHeader>
        <DialogTitle>{{ m.addSource }}</DialogTitle>
      </DialogHeader>
      <SourceForm ref="form" @saved="saved">
        <template #default="{ busy }">
          <Button type="button" variant="outline" :disabled="busy" @click="setOpen(false)">{{ m.cancel }}</Button>
        </template>
      </SourceForm>
    </DialogContent>
  </Dialog>
</template>
