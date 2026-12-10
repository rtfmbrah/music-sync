<script setup lang="ts">
import { Pipette } from "@lucide/vue"
import { computed } from "vue"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import { accents, appearance, motions, textSizes, themes, type Accent, type Motion, type TextSize, type Theme } from "@/lib/appearance"
import { m } from "@/lib/i18n"

// Settings → Appearance: theme, accent colour, text size and motion, kept in this browser.
// Every change shows at once across the whole interface, so there is nothing to save.
const themeLabel: Record<Theme, string> = { system: m.themeSystem, dark: m.themeDark, light: m.themeLight }
const accentLabel: Record<Accent, string> = {
  amber: m.accentAmber, coral: m.accentCoral, pink: m.accentPink, violet: m.accentViolet,
  sky: m.accentSky, teal: m.accentTeal, green: m.accentGreen, custom: m.accentCustom,
}
const textLabel: Record<TextSize, string> = { small: m.textSmall, default: m.textDefault, large: m.textLarge }
const motionLabel: Record<Motion, string> = { system: m.themeSystem, reduce: m.motionReduce, full: m.motionFull }
const presets = accents.filter(accent => accent !== "custom")

const accentName = computed(() => appearance.accent === "custom" ? appearance.custom.toUpperCase() : accentLabel[appearance.accent])

/** A toggle group may report no value when the pressed item is pressed again. */
function choose<T extends string>(options: readonly T[], value: unknown, set: (value: T) => void) {
  if (options.includes(value as T)) set(value as T)
}

function pick(event: Event) {
  appearance.custom = (event.target as HTMLInputElement).value
  appearance.accent = "custom"
}
</script>

<template>
  <div class="appearance">
    <div class="appearance-row">
      <span id="theme-label" class="setting-label">{{ m.theme }}</span>
      <ToggleGroup :model-value="appearance.theme" type="single" variant="outline" size="sm" aria-labelledby="theme-label"
        @update:model-value="value => choose(themes, value, theme => appearance.theme = theme)">
        <ToggleGroupItem v-for="theme in themes" :key="theme" :value="theme">{{ themeLabel[theme] }}</ToggleGroupItem>
      </ToggleGroup>
    </div>
    <fieldset class="appearance-row">
      <legend class="setting-label">{{ m.accentColour }}</legend>
      <div class="accent-picker">
        <div class="accent-swatches">
          <label v-for="accent in presets" :key="accent" class="accent-swatch" :data-accent="accent" :title="accentLabel[accent]">
            <input v-model="appearance.accent" type="radio" name="accent" :value="accent" :aria-label="accentLabel[accent]" />
          </label>
          <label class="accent-swatch" data-accent="custom" :title="m.accentCustom" :style="{ '--swatch': appearance.custom }">
            <input v-model="appearance.accent" type="radio" name="accent" value="custom" :aria-label="m.accentCustom" />
            <Pipette v-if="appearance.accent !== 'custom'" :size="14" aria-hidden="true" />
          </label>
        </div>
        <label v-if="appearance.accent === 'custom'" class="accent-colour">
          <input type="color" :value="appearance.custom" :aria-label="m.pickColour" @input="pick" />
          <span aria-hidden="true">{{ accentName }}</span>
        </label>
        <span v-else class="accent-name" aria-hidden="true">{{ accentName }}</span>
      </div>
    </fieldset>
    <div class="appearance-row">
      <span id="text-label" class="setting-label">{{ m.textSize }}</span>
      <ToggleGroup :model-value="appearance.text" type="single" variant="outline" size="sm" aria-labelledby="text-label"
        @update:model-value="value => choose(textSizes, value, text => appearance.text = text)">
        <ToggleGroupItem v-for="size in textSizes" :key="size" :value="size">{{ textLabel[size] }}</ToggleGroupItem>
      </ToggleGroup>
    </div>
    <div class="appearance-row">
      <span id="motion-label" class="setting-label">{{ m.motion }}</span>
      <div class="appearance-control">
        <ToggleGroup :model-value="appearance.motion" type="single" variant="outline" size="sm" aria-labelledby="motion-label"
          aria-describedby="motion-note" @update:model-value="value => choose(motions, value, motion => appearance.motion = motion)">
          <ToggleGroupItem v-for="motion in motions" :key="motion" :value="motion">{{ motionLabel[motion] }}</ToggleGroupItem>
        </ToggleGroup>
        <p id="motion-note" class="setting-note">{{ m.motionNote }}</p>
      </div>
    </div>
  </div>
</template>
