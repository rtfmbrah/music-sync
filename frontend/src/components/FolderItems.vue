<script setup lang="ts">
import { ChevronRight, FolderOpen } from "@lucide/vue"
import LazyDetails from "@/components/LazyDetails.vue"
import LibraryItem from "@/components/LibraryItem.vue"
import type { Asset } from "@/lib/api"
import type { Folder } from "@/lib/library"
import { useProgressive } from "@/lib/progressive"

const props = defineProps<{ folder: Folder }>()
defineEmits<{ edit: [asset: Asset] }>()
const folders = useProgressive(() => props.folder.folders)
const assets = useProgressive(() => props.folder.assets)
</script>

<template>
  <ul class="folder-items">
    <li v-for="child in folders" :key="child.name">
      <LazyDetails class="folder-node">
        <template #summary><ChevronRight class="folder-chevron" :size="16" aria-hidden="true" /><FolderOpen class="text-muted-foreground" :size="16" aria-hidden="true" /><span>{{ child.name }}</span></template>
        <FolderItems :folder="child" @edit="$emit('edit', $event)" />
      </LazyDetails>
    </li>
    <LibraryItem v-for="asset in assets" :key="asset.id" :asset="asset" :queue="folder.assets" show-filename @edit="$emit('edit', $event)" />
  </ul>
</template>
