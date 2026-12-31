import {
  claimAction,
  loadClaimPage,
  startProfileChallengeAction,
  verifyProfileChallengeAction
} from "$lib/server/load/claim"
import { redirect } from "@sveltejs/kit"

export async function load({ request, parent, url }) {
  const parentData = await parent()
  if (parentData.user_session) redirect(303, "/")
  return loadClaimPage(request, async () => parentData, url)
}

export const actions = {
  default: claimAction,
  startChallenge: startProfileChallengeAction,
  verifyChallenge: verifyProfileChallengeAction
}
