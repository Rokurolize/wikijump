import type { UserViewResult, UserViewUser } from "./deepwell/user"
import type { UserType } from "$lib/types"

export const WIKIDOT_USER_INFO_MISSING = "User does not exist."

export type UserView = (
  siteId: number,
  locales: string[],
  sessionToken: undefined,
  target: string
) => Promise<UserViewResult>

export type LoadAvatar = (hash: number[]) => Promise<string>

export interface PublicUser {
  userId: number
  name: string
  slug: string
  accountType?: UserType | "free"
  isPro?: boolean
  karmaLevel?: "none" | "medium" | "high" | "very high"
  karma?: number
  staffPositions: string[]
  realName?: string
  gender?: string
  birthday?: string
  location?: string
  website?: string
  websiteHref?: string
  createdAt: string
  since?: WikidotUserSinceOdate
  avatar?: string
}

export interface WikidotUserSinceOdate {
  epochSeconds: number
  text: string
  className: string
}

export interface PrivateMessageControl {
  label: string
}

export interface ProfileActionControl {
  label: string
}

export type ContactControlState =
  | "anonymous"
  | "self"
  | "unavailable"
  | "none"
  | "outgoing-request"
  | "incoming-request"
  | "existing-contact"

export interface ContactControl extends ProfileActionControl {
  state: ContactControlState
  relationId?: number
}

export interface UserInfoFound {
  status: 200
  view: "user_found"
  user: PublicUser
  karmaEnabled: boolean
  privateMessageControl: PrivateMessageControl
  contactControl: ContactControl
  abuseReportControl: ProfileActionControl
}

export interface UserInfoMissing {
  status: 200
  view: "user_missing"
  error: string
}

const PRIVATE_MESSAGE_CONTROL: PrivateMessageControl = Object.freeze({
  label: "Write private message"
})

const CONTACT_CONTROL: ContactControl = Object.freeze({
  label: "Add to contacts",
  state: "anonymous"
})

const ABUSE_REPORT_CONTROL: ProfileActionControl = Object.freeze({
  label: "flag user as abusive"
})

const importedKarmaLevel = (karma: number): PublicUser["karmaLevel"] => {
  switch (karma) {
    case 0:
      return "none"
    case 2:
      return "medium"
    case 3:
      return "high"
    case 4:
      return "very high"
    default:
      return undefined
  }
}

const nonemptyPublicField = (value: string | null): string | undefined =>
  value !== null && value.trim() !== "" ? value : undefined

const BIRTHDAY_MONTHS = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec"
] as const

const importedBirthdayDisplay = (birthday: string): string | undefined => {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/u.exec(birthday)
  if (!match) return undefined
  const year = match[1]
  const monthIndex = Number(match[2]) - 1
  const day = Number(match[3])
  const month = BIRTHDAY_MONTHS[monthIndex]
  if (month === undefined || day < 1 || day > 31) return undefined
  return `${day} ${month} ${year}`
}

const WIKIDOT_USER_SINCE_ODATE_FORMAT_CLASS =
  "format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%20%28%25O%20ago%29"

const wikidotUserSinceOdate = (createdAt: string): WikidotUserSinceOdate | undefined => {
  const createdAtMs = Date.parse(createdAt)
  if (!Number.isFinite(createdAtMs)) return undefined
  const epochSeconds = Math.floor(createdAtMs / 1000)
  const date = new Date(epochSeconds * 1000)
  const day = String(date.getUTCDate()).padStart(2, "0")
  const month = BIRTHDAY_MONTHS[date.getUTCMonth()]
  if (month === undefined) return undefined
  const year = String(date.getUTCFullYear())
  const hour = String(date.getUTCHours()).padStart(2, "0")
  const minute = String(date.getUTCMinutes()).padStart(2, "0")
  return {
    epochSeconds,
    text: `${day} ${month} ${year} ${hour}:${minute}`,
    className: `odate time_${epochSeconds} ${WIKIDOT_USER_SINCE_ODATE_FORMAT_CLASS}`
  }
}

export const resolveProfileContactState = (
  targetUserType: UserType | `${UserType}` | "wikidot" | undefined,
  actorUserId: number | undefined,
  resolved: { state: ContactControlState; relationId?: number }
): { state: ContactControlState; relationId?: number } => {
  if (targetUserType === "wikidot" && actorUserId !== undefined) {
    return { state: "unavailable" }
  }
  return resolved
}

const importedWebsiteHref = (website: string): string | undefined => {
  if (website.startsWith("http://") || website.startsWith("https://")) {
    return website
  }
  if (website.startsWith("//") || /^[a-zA-Z][a-zA-Z0-9+.-]*:/u.test(website)) {
    return undefined
  }
  return `https://${website}`
}

const projectPublicUser = async (
  user: UserViewUser,
  loadAvatar: LoadAvatar | undefined,
  staffPositions: string[],
  karmaEnabled: boolean
): Promise<PublicUser> => {
  if (user.name === null || user.slug === null) {
    throw new Error("Found user view response has no public identity")
  }

  const avatar =
    user.avatar_s3_hash !== null && loadAvatar
      ? await loadAvatar(user.avatar_s3_hash)
      : undefined

  const imported = user.user_type === "wikidot"
  const isPro = imported ? Boolean(user.is_pro) : false
  const karmaLevel =
    karmaEnabled && imported ? importedKarmaLevel(user.karma) : undefined
  const karma = karmaEnabled && imported ? user.karma : undefined
  const includeImportedProfile = imported && !user.is_deleted
  const realName = includeImportedProfile
    ? nonemptyPublicField(user.real_name)
    : undefined
  const gender = includeImportedProfile ? nonemptyPublicField(user.gender) : undefined
  const importedBirthday = includeImportedProfile
    ? nonemptyPublicField(user.birthday)
    : undefined
  const birthday =
    importedBirthday === undefined ? undefined : importedBirthdayDisplay(importedBirthday)
  const location = includeImportedProfile ? nonemptyPublicField(user.location) : undefined
  const importedWebsite = includeImportedProfile
    ? nonemptyPublicField(user.website)
    : undefined
  const websiteHref =
    importedWebsite === undefined ? undefined : importedWebsiteHref(importedWebsite)
  const website = websiteHref === undefined ? undefined : importedWebsite
  const since = wikidotUserSinceOdate(user.created_at)

  return {
    userId: user.user_id,
    name: user.name,
    slug: user.slug,
    ...(imported
      ? user.is_pro
        ? {}
        : { accountType: "free" }
      : { accountType: user.user_type }),
    ...(isPro ? { isPro: true } : {}),
    ...(karmaLevel === undefined ? {} : { karmaLevel }),
    ...(karma === undefined ? {} : { karma }),
    staffPositions,
    ...(realName === undefined ? {} : { realName }),
    ...(gender === undefined ? {} : { gender }),
    ...(birthday === undefined ? {} : { birthday }),
    ...(location === undefined ? {} : { location }),
    ...(website === undefined ? {} : { website, websiteHref }),
    createdAt: user.created_at,
    ...(since === undefined ? {} : { since }),
    ...(avatar === undefined ? {} : { avatar })
  }
}

export const loadWikidotUserInfo = async ({
  siteId,
  locales,
  target,
  userView,
  loadAvatar
}: {
  siteId: number
  locales: string[]
  target: string
  userView: UserView
  loadAvatar?: LoadAvatar
}): Promise<UserInfoFound | UserInfoMissing> => {
  const response = await userView(siteId, locales, undefined, target)
  const responseType = response.type

  if (responseType === "user_missing") {
    return {
      status: 200,
      view: "user_missing",
      error: WIKIDOT_USER_INFO_MISSING
    }
  }

  if (responseType !== "user_found") {
    throw new Error(`Unexpected user view response '${responseType}'`)
  }

  const karmaEnabled = response.data.karma_enabled ?? true
  const staffPositions = response.data.staff_positions ?? []

  return {
    status: 200,
    view: "user_found",
    user: await projectPublicUser(
      response.data.user,
      loadAvatar,
      staffPositions,
      karmaEnabled
    ),
    karmaEnabled,
    privateMessageControl: PRIVATE_MESSAGE_CONTROL,
    contactControl: CONTACT_CONTROL,
    abuseReportControl: ABUSE_REPORT_CONTROL
  }
}
