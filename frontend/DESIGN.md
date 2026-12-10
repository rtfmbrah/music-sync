# Frontend design contract

This document is the design contract for every page in the Vue UI. New pages and changes to existing pages follow it. Tokens live in `frontend/src/styles/theme.css` under `:root`. The workflow is described in the project skill [`music-sync-frontend`](../.agents/skills/music-sync-frontend/SKILL.md), and the vendored design references are listed in [`docs/skills.md`](../docs/skills.md).

## Direction

The UI is a local tool for managing a music library. It sits on a graphite ground with one action colour, amber by default. Cover art is the signature detail: the playlist's own cover is the only large image, and tracks and albums show small covers in their rows. Everything else stays quiet: flat surfaces, thin borders, and little colour outside the actions.

## Colour tokens

The values below are the default Dark theme. The Light theme and accent choices are under Themes and accents.

| Token | Value | Role |
| --- | --- | --- |
| background | `#1d1e21` | Page ground |
| rail | `#18191b` | Navigation rail |
| card | `#25262a` | Panels, rows, and dialogs |
| foreground | `#ecebe7` | Primary text |
| muted-foreground | `#a9a8a2` | Descriptions, meta text, and secondary labels |
| primary | `#e8b54d` | Actions and the active state only |
| primary-foreground | `#231a06` | Text on primary |
| success | `#8ccf9c` | Completed state and confirmations |
| destructive | `#f28b7d` | Errors and destructive actions |
| border | `#36373c` | Dividers, card edges, and row separators |
| input | `#5a5b62` | Form control borders |

The primary accent marks actions, the active navigation item, the review count and work in progress (the running-job icon and the busy status dot). It is not used for decoration or headings.

## Themes and accents

Theme is System, Dark, or Light; the default is Dark. Accent is Amber (default), Coral, Pink, Violet, Sky, Teal, or Green, or "Your colour" (see Settings). Both choices are stored per browser in localStorage under `music-sync.appearance` and applied as `data-theme` and `data-accent` on `<html>`, plus the `dark` class for shadcn-vue. Colour transitions are suppressed for two frames during a switch.

Light theme tokens, defined under `:root` in `frontend/src/styles/theme.css` for `data-theme="light"`:

| Token | Value |
| --- | --- |
| background | `#f2f2f3` |
| rail | `#e8e8ea` |
| card | `#ffffff` |
| foreground | `#1d1e21` |
| muted-foreground | `#5c5d64` |
| destructive | `#b3261e` |
| success | `#1f7a3a` |
| border | `#d6d6db` |
| input | `#7f8088` |

Accent values come from the `--swatch-amber`, `--swatch-sky`, `--swatch-teal`, and `--swatch-pink` tokens, with one value per theme:

| Accent | Dark | Light |
| --- | --- | --- |
| Amber | `#e8b54d` | `#8a5a00` |
| Sky | `#7fb6ee` | `#1f5fa8` |
| Teal | `#5fc6bb` | `#0f6e66` |
| Pink | `#ee9ad2` | `#a33a7f` |

Light accents carry white text on filled buttons. Every accent reaches at least 4.5:1 as text on its theme's background and card. The Playwright suite checks all eight theme and accent combinations with axe WCAG 2.1 AA.

## Shape and type

The radius token is `.375rem` (6px) for cards, controls, and cover images. Use Manrope only. Do not add a second display typeface.

| Element | Size | Weight |
| --- | --- | --- |
| Page title | 1.75rem | 600 |
| Section title | 1rem | 600 |
| Body | .9rem | regular |
| Meta | .78rem | regular |

Use sentence case everywhere, including headings, buttons, labels, and table headers. Weights are 400 to 600 only. Record titles use 550, and headings use 600. Hierarchy comes from size and colour.

## Row heights

Rows have fixed heights so that lists scan evenly. Track rows use `--row-track: 2.5rem`. Record rows use `--row-record: 3.5rem`. The playlist comparison puts the original and shared columns in one grid, so their rows align row for row. Both column headers are 3rem, and the 3rem gap between the columns holds the connector lines. A Playwright test asserts that every original and shared row starts on the same line, and that a phone shows only the shared list.

## Shared components

Components live in `frontend/src/components/`. Use an existing component before writing a new one.

- `PageHeader`: the title and an `actions` slot for page-level buttons. Every page starts with it. The `description` prop stays optional, and new pages do not use it.
- `TrackRow`: a fixed-height numbered track row with an `actions` slot, an optional `cover` prop, an `index` slot that replaces the number (used for the drag handle), and a `meta` slot after the title (used for markers). Use it for every track list.
- `PlaylistDiff`: the playlist comparison. It pairs the original and shared entries (`compare` in `frontend/src/lib/playlistDiff.ts`) and draws SVG lines (`.diff-links`) that join a moved track's old and new row. Hovering a moved row highlights its line in the accent colour. Unchanged runs of four or more rows fold to two context rows on each side, with a "Show N unchanged tracks" button in the shared column. The comparison always folds unchanged runs. With no change at all, the whole list is one "Show N unchanged tracks" row. Rows the owner opened stay open while edits move the folds around them, because the opened state is kept per row key, not per fold. Each connector line end widens from the line's thickness to the full row height and fades from the line colour into the row colour, using SVG linear gradients. Moved rows carry a faint tint (`--diff-moved-row`). The hovered link fades from the primary colour into the accent row colour. The SVG row unit includes the 1px hairline between rows, so lines no longer drift on long playlists.
- `SharedTrackRow` and `OriginalTrackRow`: the rows of `PlaylistDiff`. They take plain-value props, so an edit re-renders only the rows that changed. Rows use `content-visibility: auto`.
- `useRowDrag` in `frontend/src/lib/rowDrag.ts`: drag by the row number, with pointer events, so mouse, pen and touch work. The grip icon shows on hover, and always on touch screens. The drop gap is a 3px accent line with a ring, the window scrolls near its top and bottom edges, and Escape cancels. Arrow buttons and Remove stay for keyboard use.
- Comparison markers: added rows have a 2px success-colour inset bar. Removed rows have a destructive bar and a struck-through muted title, and the original side shows a Restore button (Undo2 icon). Moved rows have a muted bar and "From N", the old position. Missing tracks show "Unavailable" in the destructive colour (YouTube reports the video unavailable) or "Not downloaded" in muted text (no sync has loaded it yet). The labels come from `missingLabel` in `frontend/src/lib/format.ts`.
- On phones (680px and below, through `useMediaQuery` in `frontend/src/lib/media.ts`), only the shared list shows. Removed tracks stay in place as rows without a number, marked "Removed", with Restore.
- `AddTracks` (`components/AddTracks.vue`): the row under the shared playlist on a source page. It holds `LibraryPicker` beside a field for a YouTube link or video ID, and it emits `add` with track IDs.
- `LibraryPicker` (`components/LibraryPicker.vue`): a popover opened by "Add from library". The search field has the focus as soon as it opens. Arrows move through the results, and Enter or a click marks a track. Several tracks can be marked, and tracks already in the playlist show "In playlist". It lists at most 60 results, with a note "N of M shown", and searching narrows the list. The footer shows the covers of the last marked tracks stacked on each other, a count, "Clear", and "Add N tracks". Tracks are added at the end, in the order they were marked.
- New add-track UI uses these components, not a native select.
- `CoverArt`: a cover image with a glyph fallback when no image exists. Its `kind` (`playlist`, `track`, or `album`) picks the glyph: ListMusic, Music2, or Disc3. Sizes are `track` (28px), `row` (40px), `header` (72px), and `fill`, which fills its container and is used by Sources tiles.
- `PlayerBar`: the one small player for the Library. Clicking a track's or album row's cover plays it; the queue is the album or folder the track was started from. The bar shows cover, title, artist, previous, play or pause, and next, plus a seek bar and a lyrics button (MicVocal icon). It sits above the bottom navigation on phones and supports the Media Session (lock screen) controls. The current track's row is highlighted. A volume slider and a mute button (Volume2, Volume1, and VolumeX icons) set the volume, and the volume shows as a percentage beside the slider. On desktop, the mouse wheel over the bar changes the volume by 5% per step, or by 1% with Shift. Volume and mute persist in localStorage under `music-sync.volume`. On phones the slider is hidden, because phones set volume with their own buttons. On phones the page actions (Add source, Sync all) sit above the bar. The content lines up with the centred page column in three zones: track (cover, title, and artist, each on one line with an ellipsis), controls with the position bar under them, and volume, percentage, lyrics, and close. Between 921 and 1180 px the volume number is hidden and the slider is shorter. [Media Session API](https://developer.mozilla.org/en-US/docs/Web/API/Media_Session_API)
- `LyricsSheet`: a side sheet on the right on desktop and a full-screen sheet on phones. It opens from the PlayerBar lyrics button and from "Edit lyrics" or "Write lyrics" in the tag editor. Read mode follows playback for synced LRC lyrics: the current line is highlighted and scrolled into view, the follow pauses for 4 s after the user scrolls, and a click on a line plays the track from that time. Lines without a time stay in place, and plain lyrics show as text. Edit mode is a full-height text editor. "Set time" (or Alt+Enter) writes the playing time as [mm:ss.xx] before the line under the caret and moves to the next line; it works only while this track is playing. "Save lyrics" stores an owner edit. Leaving with unsaved changes asks "Discard your changes?". The tag editor shows only a summary ("N lines, synced" or "No lyrics yet."), and its lyrics button is disabled until unsaved tag changes are saved. The panel has no status label and no time-stamp hint under the editor. "Open file" (FileUp icon) loads a .lrc or text file of at most 64 KiB into the editor. It sits in the edit toolbar and in the empty state. Only text is accepted; BOM and CRLF are normalised. On desktop the sheet slides in from the right, and on phones it rises from the bottom. Reduced motion turns this off.
- `ui/dropdown-menu`: hand-written dropdown components (DropdownMenu, Trigger, Content, Item with a destructive variant) built on reka-ui and following the shadcn-vue API. [reka-ui dropdown menu](https://reka-ui.com/docs/components/dropdown-menu) · [shadcn-vue dropdown menu](https://www.shadcn-vue.com/docs/components/dropdown-menu)
- `EmptyState`: a title, an optional description, and an optional action. Use it instead of an ad hoc message.
- `JobDetails`: a job with its state icon. It shows one status line under the title, never two. The line is the job's own message when it has one, either what the job is doing or how it ended. Otherwise it shows the phase or status label. A paused job just says "Paused", because its message is the stale text of the step it paused in. The progress bar appears only when there is more than one unit to count. An `aside` slot holds one action, such as "View activity" on Sources, which sits on the title line beside the time, sharing its baseline.
- `JobSteps`: the timeline shown when an Activity job is opened, as a disclosure with the rotating ChevronRight, the pattern used by Library albums. It lists "Started", then each step (the source name, "Albums and genres", "Covers", or "Lyrics") with its summary, start time, and duration, then the end state with the total duration. The end state is neutral: "Finished", "Stopped" (stopped by the owner), or "Paused" (waiting to retry). It does not repeat the outcome. A running step shows no summary, because its progress is the job's status line, and its track list follows that line. A step left running in a job that is no longer active shows "Stopped before it finished.".
- Activity job controls: a running or paused sync shows Pause or Resume, and Stop, aligned with the job's text column. Until the job obeys a request, a muted note reads "Pauses after the current track" or "Stops after the current track".
- `FolderPicker`: an editable path with a Browse dialog for folders on the service host. It is used for the Import folder and the library folder on Settings. The folder list always starts with a "Parent folder" row, except at `/`. An empty folder shows "No subfolders." below that row. A failed listing shows the error above the list and keeps the previous list, so the user can navigate away.
- `LoadingState` (props `label`, `kind`: `records`, `tracks`, `tiles`, `lines`, or `playlist`, and `count`): skeletons in the shape of the content, with a screen-reader label, built on `ui/skeleton`. A skeleton fades in after 150 ms, so a fast load shows no grey flash. It pulses slowly and stops under reduced motion. Every view uses it instead of loading text, and page summaries hold their line with a skeleton.
- `LazyDetails`: a details element that renders its body only while it is open. Albums and folders use it.
- `LibraryTracks`: the Tracks view, which is the default Library view. It lists all tracks sorted by title, artist, or album, chosen in a "Sort by" shadcn `Select`. Tracks sit under letter headings A to Z, then "#". Accents are ignored, so É sits under E. Rows are `LibraryItem` at `--row-record` with an album column, which is hidden below 680 px. Only rows on screen are rendered. The current letter sticks to the top, and the next letter pushes it up. A letter index on the right jumps to a letter. It is desktop only and hidden at 920 px and below. View and sort choices are remembered in localStorage.

On phones, the letter index is hidden below 920 px, as before. `ScrollScrubber` (`components/ScrollScrubber.vue`) is a handle on the right edge that drags through the whole page, like a scrollbar. While dragging, a bubble beside it shows the letter at the top of the screen. The handle fades in while the page scrolls and fades out 1.2 s after scrolling stops. It is hidden from screen readers (`aria-hidden`), because they scroll the page itself. `LibraryTracks` uses it only for lists of more than 40 tracks. The Library view switch (Tracks, Albums, Folders) floats as a pill centred above the bottom navigation, and above the player when it shows. It uses the popover surface, a hairline border, and the bubble's shadow. The workspace has extra bottom padding, so the last rows stay reachable.

- The view switch shows icons only at 360 px and below.
- `BrandMark`: the logo. RefreshCw's sync arrows surround three audio level bars on lucide's 24 px grid, with stroke 2, in the accent colour. The same drawing is the SVG favicon at `src/assets/favicon.svg` (amber `#e8b54d`).
- `CookieImport`: pastes or reads a Netscape cookie export, checks the header and size in the browser, and offers "Save cookies" or "Replace cookies" depending on the current state. When YouTube rejects the stored cookies (`status.settings.cookies_rejected_at`), Sources shows a page notice with a "Replace cookies" button that links to `/settings/connections#cookies`, and Settings marks the cookies entry as a problem (`dd[data-problem]`, TriangleAlert icon, destructive colour).
- `AppearanceSettings`: the Theme and accent controls on Settings.
- Settings tabs: Settings has four tabs, each at its own address. `/settings/sync` holds Automatic sync and Sync log, and is the default for `/settings`. `/settings/connections` holds the status of YouTube cookies and Navidrome, and the YouTube cookies import. Its "Refresh status" action shows only here. `/settings/library` holds the Library folder, and `/settings/appearance` holds the theme and accent. Each tab is its own component, `SyncSettings`, `ConnectionSettings`, `LibrarySettings`, or `AppearanceSettings`, and owns its state, so only the Sync tab polls the schedule. The tabs are router links in a `nav` (`.page-tabs`, in `styles/page.css`) with `aria-current="page"` on the open one. They are not ARIA tabs, because each tab is a page address. The open tab is underlined in the action colour. On phones the line scrolls sideways. Use `.page-tabs` for any future page that needs tabs.

## Layout

The page column (`.workspace`, at most 80rem) is centred in the space beside the navigation rail. The Settings header shares the 46rem width of its sections.

## Phone use (thumb zone)

On narrow screens the page's actions (`.page-header > .page-actions`) sit in a fixed bar just above the bottom navigation, which is `--nav-height: 3.75rem`. When the PlayerBar is shown on phones, the actions sit above it. The bar keeps the actions within thumb reach. Touch targets are at least 44 px on coarse pointers, with at least 8 px between them. Each bar holds one filled primary action. Destructive actions such as Remove live in an overflow menu, never as a bare button in the bar.

Phones held sideways (`max-height: 520px`) return the page actions to the page header instead of a fixed bar. At 440 px or narrower, secondary page actions marked `.narrow-icon` shrink to their icon and keep their name for screen readers. "Reset local changes" on the source page is one example.

## Sources page

Sources are cover tiles in a grid, two columns on phones. Each tile shows the playlist cover, the title, the track count, and the missing count, and links to its source page at `/sources/:id` (`SourceView.vue`). Each tile has only a sync button. Editing and removal live on the source page. A sync strip above the grid shows the overall state and the "Sync all" action.

## Source page

The page opens with an overview. A large cover (13rem, 10rem on phones) is the cover menu's button, and a caption names the cover in use: the owner's image, the YouTube cover, or the first four track covers. Beside it is `SourceForm`, the shared form for type, YouTube URL, optional name, and Save changes. `SourceDialog` only adds a source and uses the same form. Imported (local) playlists show no URL field, only Remove. Remove asks for confirmation and returns to Sources. Single tracks show the overview alone. Below, the playlist comparison sits in a collapsible "Tracks" section. `CollapsibleSection` takes `initially-open`, `lazy` (the content renders only after the first opening), and an `actions` slot beside the heading. The section remembers whether it was open. Its actions are the playlist state, refresh, Reset local changes, and Save playlist. The Tracks section shows "Unsaved changes" only while there is an unsaved draft.

A playlist that matches its original in full (no edits and no missing tracks) shows as one plain list, without the "Shared playlist" heading and without folds. Once it differs or has missing tracks, the two lists show side by side again. After the owner's first edit to such a list, the comparison shows unfolded. `CollapsibleSection` takes a `reveal` prop that opens it whatever the stored choice. Track titles in both lists link. A downloaded track opens Library at Tracks, scrolled to it with a brief highlight (`/library?track=<id>`). An unavailable track opens Review, with its group first in its section and the section opened (`/review?track=<id>`). The query is dropped after the page opens, and the router keeps the page's own scroll for these links.

The source form has no type toggle. A line under the URL says "A playlist" or "A single track", detected from the link. Editing a source shows the checkbox "Include in automatic sync". The page description and the cover caption are removed.

Segmented toggle groups show the chosen segment in the foreground colour on a 12% foreground tint, and the other segments are muted.

## Review page

The page summary is one sentence under the title, such as "N to decide, N without a match, N replaced." The page has three sections.

"To decide" holds one card per track with pending suggestions. The card header shows a track glyph cover, the title, "artist, length", "In `<playlists>`", and the amber "Original on YouTube" link. Suggestion rows stay on one line at every width. Their title and meta are cut with an ellipsis, and each has a "Listen" text link and "Use this". "Use this" is filled when the audio matched and outlined otherwise. A suggestion whose fingerprint matched the original shows "Same audio as the original" in the success colour. The card foot has "Choose a replacement" and "None of these", which dismisses all pending suggestions.

"No match yet" and "Replaced" are disclosures in a record list, like Activity jobs, with a rotating chevron and a 40 px cover. The cover is the replacement's library cover, or the track glyph when there is none. The summary shows the title and "artist, length", or "Replaced by `<title>`", with the playlists on the right. Opened, an entry has no divider lines and is indented under its cover. It shows "Original: artist, length", or "No match found yet.", with "Original on YouTube". Then it lists every suggestion. The replacement comes first and is marked "Replacement" with "Undo". Other suggestions have "Use this". Below them are "Search again", which appears only without a replacement and with a known title, and "Choose a replacement".

"Choose a replacement" opens a form with three modes in a toggle group, the same group as the cookie import: "YouTube" (a link or video ID, downloaded by the next sync), "Library" (a search of library tracks by title and artist words, showing up to 6 matches with artist and length), and "File" (an audio file from the computer, uploaded with progress). Library and file replacements apply at once and confirm with "Using X.". Escape also closes the form, and focus returns to the button that opened it. A deleted video shows "Listed after `<title>`" and no hint text. Its empty original row is hidden, and it has no search. The page shows no thumbnails. Only the YouTube mode contacts YouTube.

## Settings

Settings has four tabs, described under shared components. Schedule, library, and appearance changes save at once. The Navidrome connection has Save and Discard. The Sync tab has a "Schedule" section with an "Automatic sync" switch, an Interval or Cron toggle, presets, and "Next sync in" with the date. It shows a skeleton while loading. The switch and the mode save immediately, the interval saves 500 ms after the last change, and a cron expression saves 700 ms after the last change once it has five fields. `useSchedule` in `frontend/src/lib/schedule.ts` does this. It polls every 30 s, and it never overwrites a pending edit. `useOptions` in `frontend/src/lib/options.ts` loads and saves `/api/settings/options`.

The Connections tab starts with `ConnectionOverview`, which shows the services side by side with dividers. Each service has a `PlatformMark` above its name and a green tick or a red cross. YouTube uses `--swatch-coral` and Navidrome uses `--swatch-sky`, in the overview and the section titles. Its refresh is icon only. Below it is one section per service. YouTube has the cookies textarea, with "Upload file" on the left and "Replace cookies" on the right. Upload saves at once. The textarea is 10rem tall. Cookies that are stored show "Saved" in the success colour with a tick. The section also has request pacing. The YouTube Music web API is always on and has no setting in the UI. Navidrome has the address, the library path, the sign-in (password or API key), the cover upload token (optional, with no note under it), the Save, Discard, and Forget connection actions, and the publish switch. The page refreshes every 60 s while it is visible, and on window focus at most every 10 s. A refresh does not reset a form that is being edited.

The Library tab holds the Library folder and a section titled "Automatic lookups and files" with its switches.

The controls are `Switch` (`ui/switch`, built on reka), `SwitchSetting` (a labelled switch row), and `NumberSetting`. Settings forms, switch rows, the cookies field, and the pacing strip share one width, `--setting-measure` (40rem), on `.settings-section`. `NumberSetting` is one cell of a `.number-strip`. Three cells sit in a bordered strip with hairline dividers, each with its label above and the number at 1.75rem in tabular figures, with the unit beside it. While a cell is being edited, its number turns the accent colour, and the cell gets a faint accent tint and a 2px accent line at the bottom, like the interval timer. Below 560 px the cells stack, with the label left and the number right. `EnvBadge` (`components/EnvBadge.vue`) shows a lock icon and "Set by environment variables" on a violet tint (`--swatch-violet`), so it never reads as a note. `SwitchSetting` shows it right of a locked switch. In a `.setting-stack`, the rows use a subgrid so that all switches share one column. Below 560 px the badge moves under the text. Navidrome fields show it at the right end of the label row (`.field-head`). Pacing cells show it under the number. The control's `aria-describedby` points at the badge. `DurationField` takes days, hours, and minutes as DD HH MM digits. Digits are typed from the right, and typed digits show in the accent while the field has focus. `CronField` reads the expression in words above the field, and shows the field names below it, with the field under the caret in the accent. A hint line sits under it. Its logic is in `frontend/src/lib/cron.ts`.

Appearance offers the theme, seven accents (amber, coral, pink, violet, sky, teal, and green), and "Your colour". The contrast of "Your colour" is computed to at least 4.5:1 against the page (`accentFor` in `frontend/src/lib/appearance.ts`). Text size is small, default, or large, which sets the root to 93.75%, 100%, or 112.5%. Motion is System, Reduced, or Full.

## Stylesheets

`src/style.css` only imports Tailwind, tw-animate-css, and the modules in `src/styles/`, in cascade order. The modules are theme, shell, page, lists, sources, jobs, playlist, add-tracks, forms, library, skeleton, review, settings, source-page, player, lyrics, and motion. Each feature keeps its own breakpoints (media queries) in its module. `motion.css` comes last. It holds the shared transitions, the disclosure animation, the overlay timing, the page fade, and the global reduced-motion rule, and it must stay after the features it overrides. Put a new rule in the module of the feature it belongs to. A new feature gets its own module, imported before `motion.css`.

## Motion

One easing curve is used everywhere: `cubic-bezier(.22, 1, .36, 1)`, exposed as `--ease-out`. It comes from the vendored unslop motion tokens. Durations are `--duration-fast` (.15s) for hover, press, and toggles, `--duration-base` (.24s) for disclosures, sections, dialogs, and page changes, and `--duration-enter` (.32s) for the phone lyrics sheet. Selects and dropdown menus open in .18s, and overlays leave in .15s. The `@theme` block sets Tailwind's default transition duration and timing function to the same values. tw-animate overlays take the curve through `--tw-ease` and `--tw-animation-duration`. The only exception is the sync icon's double turn, which keeps its own ease-in-out curve.

Disclosures (`<details>` in Activity jobs, Library albums and folders, and Review entries) unfold to their height and fold back with opacity, using `::details-content` with `interpolate-size: allow-keywords` where the browser supports it. Where the stylesheet cannot animate them, the `v-unfold` directive (`src/lib/unfold.ts`) sits on every disclosure and animates the `<details>` height with the Web Animations API, fading the body in the same way, with the same curve and 240 ms. A click during the motion turns it around from where it is. While folding, the element carries `data-closing`, so its chevron turns back at once. Where the stylesheet animates natively, or under reduced motion, the directive does nothing. The Playwright test "unfolds a job in browsers whose stylesheet cannot animate a disclosure" covers this path by emulating such a browser. Their chevrons turn at the same pace. `LazyDetails` renders its body on the click that opens it and keeps the body after closing, so the fold can animate. Hover surfaces (rail links, rows, summaries, crumbs, the letter index, and fold buttons) change colour and background over the fast duration. Buttons scale to .98 while pressed. Progress bars tween over 400 ms.

A page fades in when it opens, using opacity only, so the fixed action bars on phones stay in place. The page wrapper is keyed by the route record, not by its parameters, so moving between sources keeps the page. Reduced motion turns all of this off. The motion setting (System, Reduced, or Full) sets `data-motion="reduce"` on the root, and all reduced-motion CSS keys on that attribute. JavaScript checks the same setting with `reducedMotion()`.

## Icons

`RefreshCw` (two arrows turning into each other) always means sync. `RotateCw` means reload or refresh data. Never use Play or Download icons for sync. When a sync button is pressed, its RefreshCw icon (class `sync-icon`) turns twice in 0.9 s with cubic-bezier(.65, 0, .35, 1), a slow start, a fast middle, and a slow stop. Reduced motion turns this off. [Lucide icons](https://lucide.dev/icons/)

## Messages

Three components carry feedback. Use the right one, and do not add inline success notes or inline error text.

- `MessageBubble` shows the result of an action: saved, started, or failed. It floats over the bottom of the content column, measured from the content box of `main`, and clears the fixed bottom bars (player, phone tab bar, and phone page actions), so the page never moves. A success uses `role="status"`, leaves after 5 s, and pauses while hovered or focused. An error uses `role="alert"` and stays until dismissed. Both live regions stay in the DOM. Raise a message with `report(text)` or `fail(problem)` from `useWorkspace()`.
- `PageNotice` (built on the shadcn `Alert`) shows a state of the page that lasts until it changes. Examples are a failed load with "Try again", the service being unavailable, YouTube rejecting the cookies, a playlist changed elsewhere, an unusual YouTube snapshot, and an unverified Navidrome update. A tone of `warning` uses `role="status"`, and `error` uses `role="alert"`. It takes an optional title and action slot.
- `FieldError` (the shadcn field error) shows an error that the owner fixes in a field or dialog. It stays under that field. Use it in dialogs, the Import folder, the schedule interval, the replacement form, the folder picker, and the lyrics editor.

Confirmations and short captions end without a period, such as "Sync started" and "Lyrics saved". Text with two sentences keeps its periods. UI copy never uses semicolons.

## Rules

- No icon in a coloured square chip.
- No middle-dot meta strings. Separate meta with commas or put each value on its own line.
- No KPI or stat strips. Summarise counts in one sentence under the page title.
- No second display typeface.
- No gradients and no decorative glows.
- No all-caps labels.
- No progress bars on finished jobs.
- A disabled button must show the reason. Use the `.busy-hint` class next to it, inside `.button-with-hint`. In Settings the hint appears only when the library path was changed.
- Form controls use the shadcn `Field` and `Input` components, or the `.select` class for selects. Do not use unstyled native controls.
- Copy has no explanatory sentences. Use at most one short sentence where one is needed.
- Links: `.text-link` is foreground with a soft underline, and `.back-link` is muted. The amber accent stays for the primary action, selection, progress, and the review count.
- Dialogs `MetadataDialog` and `SourceDialog` have no description line.

## Checks

These checks apply to any change under `frontend/`. Do not report a check as passed unless it was run.

1. Build: `npm --prefix frontend run build`.
2. Browser tests: `CHROMIUM_BIN=$(command -v chromium) npm --prefix frontend test`.
3. Screenshots: review each changed page at 1440 px and 390 px wide.
4. Anti-pattern review: walk [`.agents/skills/avoid-ai-design/references/ai-tells-catalog.md`](../.agents/skills/avoid-ai-design/references/ai-tells-catalog.md) by hand against each changed page. The upstream scanner script is not vendored.

Browser tests in `frontend/tests/` are split by page: sources, playlist, player, library, activity, settings, review, and shell (`*.spec.ts`). `tests/support/api.ts` holds the mocked REST service, `mockApi(page, options)`, with its documented `MockOptions` interface, and the shared fixtures. `tests/support/page.ts` holds page helpers such as `openTracks`, `chooseUnit`, and `axeViolations`. The files run in parallel, and the full suite takes about 30 s.
