import { createApp } from "vue"
import { createRouter, createWebHashHistory } from "vue-router"
import "@fontsource-variable/manrope/wght.css"
import "./style.css"
import App from "./App.vue"
import SourcesView from "./views/SourcesView.vue"
import PlaylistView from "./views/PlaylistView.vue"
import LibraryView from "./views/LibraryView.vue"
import JobsView from "./views/JobsView.vue"
import CandidatesView from "./views/CandidatesView.vue"
import SettingsView from "./views/SettingsView.vue"
import ImportView from "./views/ImportView.vue"
import { locale } from "./lib/i18n"
import { initAppearance } from "./lib/appearance"

const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: "/", redirect: "/sources" },
    { path: "/sources", component: SourcesView },
    { path: "/sources/:id", component: PlaylistView },
    { path: "/library", component: LibraryView },
    { path: "/import", component: ImportView },
    { path: "/jobs", component: JobsView },
    { path: "/review", component: CandidatesView },
    { path: "/settings", component: SettingsView },
    { path: "/:pathMatch(.*)*", redirect: "/sources" },
  ],
  scrollBehavior: to => to.hash ? { el: to.hash } : { top: 0 },
})

const app = createApp(App).use(router)
document.documentElement.lang = locale
initAppearance()
void router.isReady().then(() => app.mount("#app"))
