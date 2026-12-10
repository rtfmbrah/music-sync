<script setup lang="ts">
import { computed, ref, watch } from "vue"
import ConfirmDialog from "@/components/ConfirmDialog.vue"
import PlatformMark from "@/components/PlatformMark.vue"
import SwitchSetting from "@/components/SwitchSetting.vue"
import EnvBadge from "@/components/EnvBadge.vue"
import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldError, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group"
import type { Options, OptionsChange } from "@/lib/api"
import { m } from "@/lib/i18n"

// Settings → Connections → Navidrome: where it is, how Music Sync signs in, and whether
// playlists are published there. Passwords and tokens are typed, never shown.
const props = defineProps<{
  navidrome: Options["navidrome"]
  /** Saves a change and resolves to why it was refused, or to "". */
  save: (change: OptionsChange) => Promise<string>
  forget: () => Promise<string>
}>()
const emit = defineEmits<{ saved: [] }>()

const url = ref("")
const prefix = ref("")
const kind = ref<"password" | "key">("password")
const user = ref("")
const password = ref("")
const apiKey = ref("")
const token = ref("")
const error = ref("")
const publishError = ref("")
const saving = ref(false)
const forgetOpen = ref(false)

const form = () => [url.value, prefix.value, kind.value, user.value, password.value, apiKey.value, token.value].join("\n")
let baseline = form()

function reset() {
  url.value = props.navidrome.url.value ?? ""
  prefix.value = props.navidrome.library_prefix.value ?? ""
  kind.value = props.navidrome.sign_in.kind ?? "password"
  user.value = props.navidrome.sign_in.user ?? ""
  password.value = ""
  apiKey.value = ""
  token.value = ""
  baseline = form()
}
// A refresh in the background brings new values only into a form nobody is editing.
watch(() => props.navidrome, () => { if (form() === baseline) reset() }, { immediate: true })

const signIn = computed(() => props.navidrome.sign_in)
const stored = computed(() => !!props.navidrome.url.value && !props.navidrome.url.env)
// A new address forgets the sign-in given for the old one.
const movesAway = computed(() => stored.value && url.value.trim() !== (props.navidrome.url.value ?? "")
  && (signIn.value.password_stored || signIn.value.api_key_stored || props.navidrome.jellyfin_token.stored))

const change = computed(() => {
  const next: OptionsChange = {}
  const n = props.navidrome
  if (!n.url.env && url.value.trim() !== (n.url.value ?? "")) next.navidrome_url = url.value.trim()
  if (!n.library_prefix.env && prefix.value.trim() !== (n.library_prefix.value ?? "")) next.navidrome_library_prefix = prefix.value.trim()
  if (!signIn.value.env) {
    if (kind.value === "key") {
      if (apiKey.value) next.navidrome_api_key = apiKey.value
      if (signIn.value.password_stored && (apiKey.value || signIn.value.api_key_stored)) next.navidrome_password = ""
    } else {
      if (user.value.trim() !== (signIn.value.user ?? "")) next.navidrome_user = user.value.trim()
      if (password.value) next.navidrome_password = password.value
      if (signIn.value.api_key_stored && (password.value || signIn.value.password_stored)) next.navidrome_api_key = ""
    }
  }
  if (!n.jellyfin_token.env && token.value) next.jellyfin_token = token.value
  return next
})
const changed = computed(() => Object.keys(change.value).length > 0)

async function submit() {
  saving.value = true
  error.value = await props.save(change.value)
  saving.value = false
  if (!error.value) {
    reset()
    emit("saved")
  }
}

async function publish(value: boolean) {
  publishError.value = await props.save({ navidrome_publish: value })
}

/** The dialog shows a refusal itself, so it is thrown. */
async function forget() {
  const refusal = await props.forget()
  if (refusal) throw new Error(refusal)
}

const secretPlaceholder = (isStored: boolean) => isStored ? m.secretStored : ""
</script>

<template>
  <section id="navidrome" class="settings-section connection-section" aria-labelledby="navidrome-title">
    <h2 id="navidrome-title" class="section-title connection-title" tabindex="-1"><PlatformMark platform="navidrome" :size="20" /> Navidrome</h2>
    <form class="form-stack connection-form" novalidate @submit.prevent="submit">
      <Field>
        <div class="field-head">
          <FieldLabel for="navidrome-url">{{ m.serverAddress }}</FieldLabel>
          <EnvBadge v-if="navidrome.url.env" id="navidrome-url-env" />
        </div>
        <Input id="navidrome-url" v-model="url" type="url" inputmode="url" autocomplete="off" spellcheck="false" :disabled="navidrome.url.env"
          placeholder="https://navidrome.example.com" :aria-describedby="navidrome.url.env ? 'navidrome-url-env' : movesAway ? 'navidrome-url-note' : undefined" />
        <FieldDescription v-if="movesAway" id="navidrome-url-note">{{ m.newAddressForgetsSignIn }}</FieldDescription>
      </Field>
      <Field>
        <div class="field-head">
          <FieldLabel for="navidrome-prefix">{{ m.navidromeLibraryPath }}</FieldLabel>
          <EnvBadge v-if="navidrome.library_prefix.env" id="navidrome-prefix-env" />
        </div>
        <Input id="navidrome-prefix" v-model="prefix" autocomplete="off" spellcheck="false" :disabled="navidrome.library_prefix.env"
          placeholder="/music" :aria-describedby="navidrome.library_prefix.env ? 'navidrome-prefix-note navidrome-prefix-env' : 'navidrome-prefix-note'" />
        <FieldDescription id="navidrome-prefix-note">{{ m.navidromeLibraryPathNote }}</FieldDescription>
      </Field>
      <fieldset class="connection-sign-in">
        <legend class="setting-label field-head">{{ m.signIn }}<EnvBadge v-if="signIn.env" /></legend>
        <template v-if="!signIn.env">
          <ToggleGroup :model-value="kind" type="single" variant="outline" size="sm" :aria-label="m.signInKind"
            @update:model-value="value => { if (value === 'password' || value === 'key') kind = value }">
            <ToggleGroupItem value="password">{{ m.password }}</ToggleGroupItem>
            <ToggleGroupItem value="key">{{ m.apiKey }}</ToggleGroupItem>
          </ToggleGroup>
          <div v-if="kind === 'password'" class="form-inline">
            <Field>
              <FieldLabel for="navidrome-user">{{ m.userName }}</FieldLabel>
              <Input id="navidrome-user" v-model="user" autocomplete="off" spellcheck="false" />
            </Field>
            <Field>
              <FieldLabel for="navidrome-password">{{ m.password }}</FieldLabel>
              <Input id="navidrome-password" v-model="password" type="password" autocomplete="new-password"
                :placeholder="secretPlaceholder(signIn.password_stored)" />
            </Field>
          </div>
          <Field v-else>
            <FieldLabel for="navidrome-key">{{ m.apiKey }}</FieldLabel>
            <Input id="navidrome-key" v-model="apiKey" type="password" autocomplete="off" :placeholder="secretPlaceholder(signIn.api_key_stored)" />
          </Field>
        </template>
      </fieldset>
      <Field>
        <div class="field-head">
          <FieldLabel for="navidrome-token">{{ m.coverToken }}</FieldLabel>
          <EnvBadge v-if="navidrome.jellyfin_token.env" id="navidrome-token-env" />
        </div>
        <Input id="navidrome-token" v-model="token" type="password" autocomplete="off" :disabled="navidrome.jellyfin_token.env"
          :placeholder="secretPlaceholder(navidrome.jellyfin_token.stored)" :aria-describedby="navidrome.jellyfin_token.env ? 'navidrome-token-env' : undefined" />
      </Field>
      <FieldError v-if="error" role="alert">{{ error }}</FieldError>
      <div class="form-actions">
        <Button type="submit" :disabled="saving || !changed">{{ saving ? m.saving : m.save }}</Button>
        <Button v-if="changed" type="button" variant="ghost" @click="reset">{{ m.discard }}</Button>
        <Button v-else-if="stored" type="button" variant="ghost" @click="forgetOpen = true">{{ m.forgetNavidrome }}</Button>
      </div>
    </form>
    <ConfirmDialog v-model:open="forgetOpen" :title="m.forgetNavidromeTitle" :description="m.forgetNavidromeDescription"
      :confirm-text="m.forgetNavidrome" :confirm="forget" />
    <SwitchSetting id="navidrome-publish" :label="m.publishPlaylists" :description="m.publishPlaylistsNote" :setting="navidrome.publish"
      :disabled="!navidrome.ready && !navidrome.publish.value" :error="publishError" @change="publish" />
  </section>
</template>
