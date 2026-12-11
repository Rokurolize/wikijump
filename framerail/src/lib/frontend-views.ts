export interface MigratedFrontendView {
  key: string
  title: string
  routePath: string
  sourceFile: string
}

export const MIGRATED_FRONTEND_VIEWS: readonly MigratedFrontendView[] = [
  {
    key: "forum-category",
    title: "Forum category view",
    routePath: "/forum/c-<id>",
    sourceFile: "src/lib/ForumModuleBody.svelte"
  },
  {
    key: "forum-thread",
    title: "Forum thread view",
    routePath: "/forum/t-<id>",
    sourceFile: "src/lib/ForumModuleBody.svelte"
  },
  {
    key: "user-profile",
    title: "User profile view",
    routePath: "/-/user/<slug>",
    sourceFile: "src/routes/(native)/[x+2d]/user/[slug]/+page.svelte"
  },
  {
    key: "user-management",
    title: "User and member management view",
    routePath: "/-/admin",
    sourceFile: "src/routes/(native)/[x+2d]/admin/MemberManagementSettings.svelte"
  },
  {
    key: "login-logout",
    title: "Login and logout views",
    routePath: "/-/login",
    sourceFile: "src/routes/(native)/[x+2d]/login/+page.svelte"
  },
  {
    key: "password-management",
    title: "Password reset and settings views",
    routePath: "/-/settings",
    sourceFile: "src/routes/(native)/[x+2d]/settings/+page.svelte"
  },
  {
    key: "private-messages",
    title: "Private messages view",
    routePath: "/-/messages",
    sourceFile: "src/routes/(native)/[x+2d]/messages/+page.svelte"
  }
]
