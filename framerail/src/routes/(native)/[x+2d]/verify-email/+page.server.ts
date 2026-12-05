import {
  loadVerifyPage,
  verifyIssueAction,
  verifyRecoverAction
} from "$lib/server/load/email-token"

export async function load({ request, parent }) {
  return loadVerifyPage(request, parent)
}

export const actions = { issue: verifyIssueAction, recover: verifyRecoverAction }
