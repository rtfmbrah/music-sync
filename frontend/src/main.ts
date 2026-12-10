import { createApp } from "vue"
import { createRouter, createWebHashHistory } from "vue-router"
import "@fontsource-variable/manrope/wght.css"
import "./style.css"
import App from "./App.vue"
import SourcesView from "./views/SourcesView.vue"
import SourceView from "./views/SourceView.vue"
import LibraryView from "./views/LibraryView.vue"
import JobsView from "./views/JobsView.vue"
import CandidatesView from "./views/CandidatesView.vue"
import SettingsView from "./views/SettingsView.vue"
import { locale } from "./lib/i18n"
import { initAppearance } from "./lib/appearance"

const router = createRouter({
  history: createWebHashHistory(),
  routes: [
    { path: "/", redirect: "/sources" },
    { path: "/sources", component: SourcesView },
    { path: "/sources/:id", component: SourceView },
    { path: "/library", component: LibraryView },
    { path: "/jobs", component: JobsView },
    { path: "/review", component: CandidatesView },
    { path: "/settings/:tab(sync|connections|library|appearance)?", component: SettingsView },
    { path: "/:pathMatch(.*)*", redirect: "/sources" },
  ],
  // A page opened at a track scrolls to it itself, and dropping the query afterwards stays put.
  scrollBehavior: (to, from) => to.hash ? { el: to.hash } : to.query.track || to.path === from.path ? false : { top: 0 },
})

const app = createApp(App).use(router)
document.documentElement.lang = locale
initAppearance()
void router.isReady().then(() => app.mount("#app"))
