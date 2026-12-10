// Reads a five-field cron expression (minute, hour, day of month, month, day of week) into plain
// words, as crontab.guru does, so the owner can check what they typed before it runs. The
// service decides whether an expression is valid; this only describes the shapes it accepts.

export const cronFieldNames = ["minute", "hour", "day of month", "month", "day of week"] as const

/** What each field takes, shown under the field the caret is in. */
export const cronFieldHints = [
  "0–59, * any, */15 every 15, 1-5 range, 1,30 list",
  "0–23, * any, */2 every 2, 9-17 range, 6,18 list",
  "1–31, * any, 1,15 list, 1-7 range",
  "1–12 or JAN–DEC, * any",
  "0–6 or SUN–SAT (0 is Sunday), * any, 1-5 Monday to Friday",
] as const

const months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
const days = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"]
const monthNames = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"]
const dayNames = ["SUN", "MON", "TUE", "WED", "THU", "FRI", "SAT"]

const part = /^(\*|\d+|[A-Za-z]{3})(?:-(\d+|[A-Za-z]{3}))?(?:\/(\d+))?$/

/** The five fields of an expression, or undefined when it does not have five. */
export function cronFields(expression: string) {
  const fields = expression.trim().split(/\s+/)
  return fields.length === 5 && fields.every(field => field.split(",").every(item => part.test(item))) ? fields : undefined
}

function value(token: string, names?: string[]) {
  const index = names?.indexOf(token.toUpperCase()) ?? -1
  return index >= 0 ? index + (names === monthNames ? 1 : 0) : Number(token)
}

function list(items: string[]) {
  return items.length < 2 ? items.join("") : `${items.slice(0, -1).join(", ")} and ${items.at(-1)}`
}

function ordinal(count: number) {
  const tail = count % 100 >= 11 && count % 100 <= 13 ? "th" : ["th", "st", "nd", "rd"][count % 10] ?? "th"
  return `${count}${tail}`
}

/** One field in words: `name` labels plain numbers, `label` turns a number into a word. */
function field(text: string, unit: string, label: (value: number) => string, names?: string[]) {
  return list(text.split(",").map((item) => {
    const [, from, to, step] = part.exec(item)!
    const every = step ? `every ${ordinal(Number(step))} ${unit}` : ""
    if (from === "*") return step ? every : `every ${unit}`
    const start = label(value(from, names))
    if (to) return `${step ? `${every} from ` : ""}${start} through ${label(value(to, names))}`
    return step ? `${every} from ${start}` : start
  }))
}

const two = (count: number) => String(count).padStart(2, "0")

/** The expression in words, or undefined when it is not five fields of numbers, names and *. */
export function describeCron(expression: string) {
  const fields = cronFields(expression)
  if (!fields) return undefined
  const [minute, hour, date, month, weekday] = fields
  const single = (text: string) => /^\d+$/.test(text)
  let time: string
  if (single(minute) && single(hour)) time = `At ${two(Number(hour))}:${two(Number(minute))}`
  else if (minute === "*" && hour === "*") time = "Every minute"
  else if (/^\*\/\d+$/.test(minute) && hour === "*") time = `Every ${minute.slice(2)} minutes`
  else if (single(minute) && hour === "*") time = `At minute ${minute} past every hour`
  else if (single(minute) && /^[\d,]+$/.test(hour)) time = `At ${list(hour.split(",").map(item => `${two(Number(item))}:${two(Number(minute))}`))}`
  else {
    const words = (text: string, unit: string) => {
      const described = field(text, unit, String)
      return described.startsWith("every") ? described : `${unit} ${described}`
    }
    time = `At ${words(minute, "minute")} past ${words(hour, "hour")}`
  }
  const on: string[] = []
  if (date !== "*") on.push(`on day ${field(date, "day", String)} of the month`)
  if (weekday !== "*") on.push(`on ${field(weekday, "day", day => days[day % 7] ?? String(day), dayNames)}`)
  const clock = single(minute) && /^[\d,]+$/.test(hour)
  const when = on.length ? ` ${on.join(" and ")}` : clock && month === "*" ? " every day" : ""
  const inMonth = month === "*" ? "" : ` in ${field(month, "month", number => months[number - 1] ?? String(number), monthNames)}`
  return `${time}${when}${inMonth}`
}

/** Which field the caret at `position` is in, counting from 0. */
export function fieldAt(expression: string, position: number) {
  const before = expression.slice(0, position).replace(/^\s+/, "")
  return Math.min(4, before.split(/\s+/).length - 1)
}
