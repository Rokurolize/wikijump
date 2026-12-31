import {
  loadRegisterPage,
  registerAction,
  reloadRegistrationChallengeAction
} from "$lib/server/load/register"
import { redirect } from "@sveltejs/kit"

export async function load({ request, parent, getClientAddress = () => "127.0.0.1" }) {
  const parentData = await parent()
  if (parentData.user_session) redirect(303, "/")
  return loadRegisterPage(request, async () => parentData, getClientAddress())
}

export const actions = {
  register: registerAction,
  reloadChallenge: reloadRegistrationChallengeAction
}
