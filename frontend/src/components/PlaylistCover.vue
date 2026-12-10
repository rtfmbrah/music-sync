<script setup lang="ts">
import { m } from "@/lib/i18n"
import { Image as ImageIcon, ImageUp, LayoutGrid } from "@lucide/vue"
import { computed, useTemplateRef } from "vue"
import CoverArt from "@/components/CoverArt.vue"
import ImageInput from "@/components/ImageInput.vue"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { api, type Playlist } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"

type Cover = Pick<Playlist, "cover_url" | "own_cover" | "youtube_cover" | "collage">

// A playlist's cover with a menu: an image of the owner's, the cover from YouTube, or the
// collage of its first four tracks, which is what a playlist shows until the owner chooses.
const props = withDefaults(defineProps<{ sourceId: number; cover: Cover; size?: "header" | "large" }>(), { size: "header" })
const emit = defineEmits<{ changed: [cover: Cover] }>()
const busy = defineModel<boolean>("busy", { default: false })
const { report, fail, refresh } = useWorkspace()
const picker = useTemplateRef<InstanceType<typeof ImageInput>>("picker")

// Only this playlist's own cover URL is shown, whatever the response carries.
const url = computed(() => {
  const value = props.cover.cover_url
  return value && new RegExp(`^/api/sources/${props.sourceId}/cover(\\?v=\\d+)?$`).test(value) ? value : undefined
})
const showsCollage = computed(() => !props.cover.own_cover && !props.cover.youtube_cover)

async function choose(action: () => Promise<unknown>, done: string) {
  const id = props.sourceId
  busy.value = true
  try {
    await action()
    const fresh = await api.playlist(id)
    if (id === props.sourceId)
      emit("changed", { cover_url: fresh.cover_url, own_cover: fresh.own_cover, youtube_cover: fresh.youtube_cover, collage: fresh.collage })
    report(done)
    void refresh()
  } catch (problem) {
    fail(problem)
  } finally {
    busy.value = false
  }
}
</script>

<template>
  <DropdownMenu>
    <DropdownMenuTrigger as-child>
      <button type="button" class="cover-edit" :aria-label="m.changeCover" :aria-busy="busy" :disabled="busy">
        <CoverArt :url="url" :collage="cover.collage" :size="size" />
        <span class="cover-edit-mark" aria-hidden="true"><ImageUp :size="size === 'large' ? 24 : 18" /></span>
      </button>
    </DropdownMenuTrigger>
    <DropdownMenuContent align="start">
      <DropdownMenuItem @select="picker?.open()"><ImageUp aria-hidden="true" /> {{ m.chooseCoverImage }}</DropdownMenuItem>
      <DropdownMenuItem v-if="cover.youtube_cover === false" @select="choose(() => api.useYoutubeCover(sourceId), m.youtubeCoverUsed)">
        <ImageIcon aria-hidden="true" /> {{ m.useYoutubeCover }}
      </DropdownMenuItem>
      <DropdownMenuItem v-if="!showsCollage" @select="choose(() => api.resetSourceCover(sourceId), m.coverReset)">
        <LayoutGrid aria-hidden="true" /> {{ m.useTrackCollage }}
      </DropdownMenuItem>
    </DropdownMenuContent>
  </DropdownMenu>
  <ImageInput ref="picker" @pick="file => choose(() => api.setSourceCover(sourceId, file), m.coverSaved)" @invalid="fail" />
</template>
