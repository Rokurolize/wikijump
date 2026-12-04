import {
  loadRegisterPage,
  registerAction,
  reloadRegistrationChallengeAction
} from "$lib/server/load/register"
import { redirect } from "@sveltejs/kit"

export async function load({ request, parent, getClientAddress = () => "127.0.0.1" }) {
  const data = await loadRegisterPage(request, parent, getClientAddress())
  if (data.isLoggedIn) redirect(303, "/")
  return data
}

export const actions = {
  register: registerAction,
  reloadChallenge: reloadRegistrationChallengeAction
}
