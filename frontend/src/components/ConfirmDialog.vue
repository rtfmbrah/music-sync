<script setup lang="ts">
import { m } from "@/lib/i18n"
import { ref, watch } from "vue"
import { AlertDialog, AlertDialogCancel, AlertDialogContent, AlertDialogDescription,
  AlertDialogFooter, AlertDialogHeader, AlertDialogTitle } from "@/components/ui/alert-dialog"
import { Button } from "@/components/ui/button"
import { FieldError } from "@/components/ui/field"
import { messageOf } from "@/lib/workspace"

const open = defineModel<boolean>("open", { required: true })
const props = defineProps<{ title: string; description: string; confirmText: string; confirm: () => Promise<void>; fallbackFocus?: () => HTMLElement | null }>()
const busy = ref(false)
const error = ref("")
let returnFocus: HTMLElement | null = null

watch(open, (value) => {
  if (value) {
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
    error.value = ""
  }
}, { flush: "sync" })

function restoreFocus(event: Event) {
  const target = returnFocus?.isConnected && !(returnFocus instanceof HTMLButtonElement && returnFocus.disabled)
    ? returnFocus : props.fallbackFocus?.()
  if (target) {
    event.preventDefault()
    target.focus()
  }
}

function setOpen(value: boolean) {
  if (!busy.value)
    open.value = value
}

async function submit() {
  if (busy.value)
    return
  busy.value = true
  error.value = ""
  try {
    await props.confirm()
    open.value = false
  } catch (problem) {
    error.value = messageOf(problem)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <AlertDialog :open="open" @update:open="setOpen">
    <AlertDialogContent class="max-h-[calc(100dvh-2rem)] overflow-y-auto" @close-auto-focus="restoreFocus">
      <AlertDialogHeader>
        <AlertDialogTitle>{{ title }}</AlertDialogTitle>
        <AlertDialogDescription>{{ description }}</AlertDialogDescription>
      </AlertDialogHeader>
      <FieldError v-if="error">{{ error }}</FieldError>
      <AlertDialogFooter>
        <AlertDialogCancel :disabled="busy">{{ m.cancel }}</AlertDialogCancel>
        <Button type="button" variant="destructive" :disabled="busy" @click="submit">{{ busy ? m.working : confirmText }}</Button>
      </AlertDialogFooter>
    </AlertDialogContent>
  </AlertDialog>
</template>
