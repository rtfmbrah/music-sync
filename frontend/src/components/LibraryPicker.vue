<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Check, ChevronDown, Library, Search } from "@lucide/vue"
import { refDebounced } from "@vueuse/core"
import { ListboxContent, ListboxFilter, ListboxItem, ListboxRoot, PopoverContent, PopoverPortal, PopoverRoot, PopoverTrigger } from "reka-ui"
import { computed, ref, shallowRef, watch } from "vue"
import CoverArt from "@/components/CoverArt.vue"
import { Button } from "@/components/ui/button"
import type { Asset } from "@/lib/api"
import { search, searchIndex } from "@/lib/library"

/**
 * Picks several library tracks at once. The search field has the focus as soon as the picker
 * opens; arrows move through the results, Enter or a click marks a track, and the footer adds
 * the marked tracks in the order they were marked.
 */
const props = defineProps<{ assets: Asset[]; present: ReadonlySet<string>; disabled?: boolean }>()
const emit = defineEmits<{ add: [trackIds: string[]] }>()

// A long library shows its first rows; searching narrows it.
const limit = 60
const open = ref(false)
const query = shallowRef("")
const term = refDebounced(query, 120)
const chosen = ref<string[]>([])

const trackId = (asset: Asset) => asset.track_id ?? asset.id
const index = computed(() => searchIndex(props.assets))
const matches = computed(() => search(index.value, term.value))
const shown = computed(() => matches.value.slice(0, limit))
const byId = computed(() => new Map(props.assets.map(asset => [trackId(asset), asset])))
// The covers of the last marked tracks, the newest on top.
const pile = computed(() => chosen.value.slice(-4).map(id => byId.value.get(id)?.cover_url ?? null))

watch(open, (value) => {
  if (!value) query.value = ""
})

function add() {
  if (!chosen.value.length) return
  emit("add", [...chosen.value])
  chosen.value = []
  open.value = false
}
</script>

<template>
  <PopoverRoot v-model:open="open">
    <PopoverTrigger as-child>
      <Button type="button" variant="outline" class="picker-trigger" :disabled="disabled">
        <Library aria-hidden="true" /> {{ m.addFromLibrary }}
        <ChevronDown class="picker-chevron" aria-hidden="true" />
      </Button>
    </PopoverTrigger>
    <PopoverPortal>
      <PopoverContent class="picker" data-slot="popover-content" align="start" :side-offset="6" :collision-padding="16">
        <ListboxRoot v-model="chosen" multiple highlight-on-hover selection-behavior="toggle" class="picker-listbox">
          <div class="picker-search">
            <Search class="picker-search-icon" :size="16" aria-hidden="true" />
            <ListboxFilter v-model="query" auto-focus class="picker-filter" :placeholder="m.pickerSearch" :aria-label="m.pickerSearch" />
          </div>
          <ListboxContent class="picker-list" :aria-label="m.libraryTracks">
            <ListboxItem v-for="asset in shown" :key="asset.id" :value="trackId(asset)" class="picker-item">
              <span class="picker-check" aria-hidden="true"><Check :size="12" :stroke-width="3" /></span>
              <CoverArt :url="asset.cover_url" kind="track" size="track" />
              <span class="picker-text">
                <span class="picker-title">{{ asset.title }}</span>
                <span v-if="asset.artist" class="picker-meta">{{ asset.artist }}</span>
              </span>
              <span v-if="present.has(trackId(asset))" class="picker-present">{{ m.inPlaylist }}</span>
            </ListboxItem>
          </ListboxContent>
          <p v-if="!matches.length" class="picker-note">{{ m.noMatches }}</p>
          <p v-else-if="matches.length > shown.length" class="picker-note">{{ m.shownOf(shown.length, matches.length) }}</p>
        </ListboxRoot>
        <div class="picker-foot">
          <span v-if="chosen.length" class="picker-pile" aria-hidden="true">
            <CoverArt v-for="(cover, place) in pile" :key="place" :url="cover" kind="track" size="track" />
          </span>
          <span class="picker-count" role="status">{{ chosen.length ? m.selectedCount(chosen.length) : m.pickTracks }}</span>
          <Button v-if="chosen.length" type="button" variant="ghost" size="sm" @click="chosen = []">{{ m.clear }}</Button>
          <Button type="button" size="sm" :disabled="!chosen.length" @click="add">{{ m.addTracks(chosen.length) }}</Button>
        </div>
      </PopoverContent>
    </PopoverPortal>
  </PopoverRoot>
</template>
