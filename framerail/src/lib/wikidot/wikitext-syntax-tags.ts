import catalog from "./wikitext-catalog.json" with { type: "json" }

export const alignmentTags = ["=", "<", ">", "=="]
const runtimeModules = [
  "AdSenseUnit",
  "ChildPages",
  "Clone",
  "Comments",
  "CountPages",
  "FeaturedSite",
  "Feed",
  "Files",
  "FlickrGallery",
  "ForumCategory",
  "ForumStart",
  "ForumThread",
  "FrontForum",
  "ListDrafts",
  "ListUsers",
  "LoggedOut",
  "MailForm",
  "ManageSite",
  "Members",
  "MembershipApply",
  "MembershipByPassword",
  "MiniActiveThreads",
  "MiniRecentPosts",
  "MiniRecentThreads",
  "NewPage",
  "NextPreviousPage",
  "OrphanedPages",
  "PageCalendar",
  "Pages",
  "PagesByTag",
  "PetitionAdmin",
  "RatedPages",
  "RecentPosts",
  "RecentThreads",
  "Search",
  "SearchAll",
  "SearchUsers",
  "SendInvitations",
  "SimpleToDo",
  "SiteChanges",
  "SiteGrid",
  "ThemePreviewer",
  "WantedPages",
  "Watchers",
  "WhoInvited"
]

export const pairedTags = new Set([
  ...alignmentTags,
  "embed",
  ...catalog.blocks
    .filter((block) => block.body === "elements" || block.body === "raw")
    .flatMap((block) => block.names)
])
export const attributeTags = new Set(
  catalog.blocks
    .filter((block) => pairedTags.has(block.names[0]) && block.head === "map")
    .flatMap((block) => block.names)
)
export const knownTags = new Set([
  ...alignmentTags,
  ...catalog.blocks.flatMap((block) => block.names)
])
export const ownLineTags = new Set([...alignmentTags, "div", "note"])
export const requiredParents: Readonly<Record<string, readonly string[]>> = {
  tab: ["tabview", "tabs"],
  row: ["table"],
  cell: ["row"],
  hcell: ["row"],
  li: ["ul", "ol"]
}

const moduleNames = new Map(
  [...runtimeModules, ...catalog.modules.flatMap((module) => module.names)].map(
    (name) => [name.toLowerCase(), name]
  )
)

const editDistance = (left: string, right: string): number => {
  let beforePrevious: number[] = []
  let previous = Array.from({ length: right.length + 1 }, (_, index) => index)
  for (let i = 1; i <= left.length; i += 1) {
    const current = [i]
    for (let j = 1; j <= right.length; j += 1) {
      const substitution = previous[j - 1] + (left[i - 1] === right[j - 1] ? 0 : 1)
      current[j] = Math.min(previous[j] + 1, current[j - 1] + 1, substitution)
      if (
        i > 1 &&
        j > 1 &&
        left[i - 1] === right[j - 2] &&
        left[i - 2] === right[j - 1]
      ) {
        current[j] = Math.min(current[j], beforePrevious[j - 2] + 1)
      }
    }
    beforePrevious = previous
    previous = current
  }
  return previous[right.length]
}

export const closestName = (
  name: string,
  candidates: Iterable<string>
): string | undefined => {
  if (name.length < 3) return undefined
  let best: string | undefined
  let bestDistance = name.length < 6 ? 2 : 3
  for (const candidate of candidates) {
    if (
      candidate.length < 3 ||
      Math.abs(candidate.length - name.length) >= bestDistance
    ) {
      continue
    }
    const distance = editDistance(name, candidate)
    if (distance < bestDistance) {
      best = candidate
      bestDistance = distance
    }
  }
  return best
}

export const moduleNamed = (name: string): string | undefined =>
  moduleNames.get(name.toLowerCase())

export const closestModule = (name: string): string | undefined => {
  const match = closestName(name.toLowerCase(), moduleNames.keys())
  return match && moduleNames.get(match)
}
