import { isWikidotSiteLanguage } from "$lib/admin/wikidot-site-languages"
import { isGoogleAnalyticsProfile } from "$lib/site-settings.js"
import { Layout } from "$lib/types"
import {
  boolean,
  custom,
  integer,
  literal,
  maxLength,
  maxValue,
  minValue,
  nullable,
  number,
  object,
  optional,
  pipe,
  regex,
  string,
  enum as vEnum
} from "valibot"

export const adminSchema = object({
  name: string(),
  slug: string(),
  tagline: string(),
  description: string(),
  defaultPage: string(),
  welcomePage: string(),
  locale: pipe(string(), custom(isWikidotSiteLanguage, "Unsupported site language")),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  siteId: number(),
  action: optional(nullable(literal("edit")))
})

export const accessPolicySchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  accessPolicy: vEnum({
    OPEN: "open",
    CLOSED: "closed",
    PRIVATE: "private"
  })
})

export const layoutSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  layout: nullable(vEnum(Layout))
})

export const analyticsSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  enabled: boolean(),
  profile: pipe(
    string(),
    custom(
      (value) => value === "" || isGoogleAnalyticsProfile(value),
      "Wrong analytics key"
    )
  )
})

export const toolbarSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  top: boolean(),
  bottom: boolean(),
  promote: boolean()
})

export const membershipSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  applicationEnabled: boolean(),
  passwordEnabled: boolean(),
  password: pipe(string(), maxLength(50))
})

export const membershipReviewSchema = object({
  siteId: number(),
  userId: number(),
  decision: vEnum({ ACCEPT: "accept", DECLINE: "decline" }),
  reply: pipe(string(), maxLength(200))
})

export const themeSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  themeType: vEnum({
    INHERIT: "inherit",
    BUILT_IN: "built_in",
    EXTERNAL: "external",
    CUSTOM: "custom"
  }),
  builtinId: pipe(number(), integer(), minValue(1)),
  externalUrl: string(),
  customCss: pipe(string(), maxLength(65_535))
})

export const autonumberSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  enabled: boolean()
})

export const navigationSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  inherit: boolean(),
  topBarPage: string(),
  sideBarPage: string()
})

export const licenseSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  inherit: boolean(),
  license: string(),
  licenseOther: pipe(string(), maxLength(300))
})

export const templateSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  templatePageId: nullable(number())
})

export const ratingSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  inherit: boolean(),
  enabled: boolean(),
  permission: vEnum({ REGISTERED: "registered", MEMBERS: "members" }),
  visibility: vEnum({ VISIBLE: "visible", ANONYMOUS: "anonymous" }),
  ratingType: vEnum({ PLUS: "plus", PLUS_MINUS: "plus_minus", STARS: "stars" })
})

export const siteIconsSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  faviconSource: optional(string(), ""),
  iosIconSource: optional(string(), ""),
  windowsTileSource: optional(string(), "")
})

export const forumNestingSchema = object({
  siteId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  maxNestLevel: pipe(number(), integer(), minValue(0), maxValue(10))
})

export const discussionSchema = object({
  siteId: number(),
  categoryId: number(),
  expectedSettingsRevision: pipe(number(), integer(), minValue(0)),
  state: vEnum({ DEFAULT: "default", ENABLE: "enable", DISABLE: "disable" })
})

export const domainSchema = object({
  siteId: number(),
  domain: pipe(string(), maxLength(253), regex(/^[A-Za-z0-9.-]*$/)),
  wwwRedirect: boolean()
})

export const roleSchema = object({
  siteId: number(),
  name: pipe(string(), maxLength(100)),
  description: pipe(string(), maxLength(500)),
  parentRoleId: number()
})

export const blockLookupSchema = object({
  siteId: number(),
  userId: number()
})
