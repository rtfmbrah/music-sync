import { enGB } from "../locales/en-GB"

// Each catalog provides the same message keys and interpolation signatures.
export type MessageCatalog = typeof enGB

const catalogs = { "en-GB": enGB } satisfies Record<string, MessageCatalog>

export const locale = "en-GB" satisfies keyof typeof catalogs
export const m = catalogs[locale]
