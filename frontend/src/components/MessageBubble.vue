<script setup lang="ts">
import { m } from "@/lib/i18n"
import { nextTick, onMounted, onUnmounted, ref, watch } from "vue"
import { useRoute } from "vue-router"
import { CircleAlert, CircleCheck, X } from "@lucide/vue"
import { Button } from "@/components/ui/button"
import { useWorkspace } from "@/lib/workspace"

/**
 * The result of the last action, floating over the bottom of the content column so the page
 * never moves. Confirmations leave after a few seconds; errors stay until dismissed.
 */
const { notice, dismiss } = useWorkspace()
const route = useRoute()
const held = ref(false)
const place = ref<Record<string, string>>({})
const successTime = 5000
let timer: ReturnType<typeof setTimeout> | undefined

/** Bars fixed to the bottom of the screen, which the message must clear. */
const bars = [".player-bar", ".rail-nav", ".page-header > .page-actions"]

function measure() {
  const main = document.getElementById("main-content")
  if (!main) return
  const box = main.getBoundingClientRect()
  const style = getComputedStyle(main)
  const left = box.left + parseFloat(style.paddingLeft)
  const width = box.width - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight)
  let bottom = 0
  for (const selector of bars) {
    const bar = document.querySelector<HTMLElement>(selector)
    if (!bar || getComputedStyle(bar).position !== "fixed") continue
    const rect = bar.getBoundingClientRect()
    // Bars stack above each other, such as a phone's page actions above its tab bar.
    if (rect.height && rect.top > window.innerHeight / 2) bottom = Math.max(bottom, window.innerHeight - rect.top)
  }
  place.value = { left: `${left}px`, width: `${width}px`, bottom: `${bottom + 16}px` }
}

function schedule() {
  clearTimeout(timer)
  if (notice.value?.tone === "success" && !held.value) timer = setTimeout(dismiss, successTime)
}

function hold(on: boolean) {
  held.value = on
  schedule()
}

function close() {
  held.value = false
  dismiss()
}

watch(() => notice.value?.id, async () => {
  held.value = false
  await nextTick()
  measure()
  schedule()
})

// Pages differ in the bars they fix to the bottom of a phone screen.
watch(() => route.path, async () => { await nextTick(); measure() })

onMounted(() => { measure(); window.addEventListener("resize", measure) })
onUnmounted(() => { clearTimeout(timer); window.removeEventListener("resize", measure) })
</script>

<template>
  <div class="bubble-dock" :style="place">
    <!-- Both live regions stay in the page, so screen readers announce what appears in them. -->
    <div role="status" class="bubble-region">
      <Transition name="bubble">
        <div v-if="notice?.tone === 'success'" :key="notice.id" class="bubble" data-tone="success"
          @mouseenter="hold(true)" @mouseleave="hold(false)" @focusin="hold(true)" @focusout="hold(false)">
          <CircleCheck :size="18" aria-hidden="true" />
          <span class="bubble-text">{{ notice.text }}</span>
          <Button size="icon-sm" variant="ghost" :aria-label="m.dismissMessage" @click="close"><X aria-hidden="true" /></Button>
        </div>
      </Transition>
    </div>
    <div role="alert" class="bubble-region">
      <Transition name="bubble">
        <div v-if="notice?.tone === 'error'" :key="notice.id" class="bubble" data-tone="error">
          <CircleAlert :size="18" aria-hidden="true" />
          <span class="bubble-text">{{ notice.text }}</span>
          <Button size="icon-sm" variant="ghost" :aria-label="m.dismissMessage" @click="close"><X aria-hidden="true" /></Button>
        </div>
      </Transition>
    </div>
  </div>
</template>
