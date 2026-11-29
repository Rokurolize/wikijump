import { client } from "./index"

export type RegistrationChallengeOperation = "add" | "subtract" | "multiply"

export interface IssuedRegistrationChallenge {
  token: string
  operation: RegistrationChallengeOperation
  left_operand: number
  right_operand: number
  expires_at: string
}

export interface VerifiedRegistrationChallenge {
  proof_token: string
  expires_at: string
}

export async function registrationChallengeIssue(
  ipAddress: string
): Promise<IssuedRegistrationChallenge> {
  return client.request("registration_challenge_issue", { ip_address: ipAddress })
}

export async function registrationChallengeVerify(
  token: string,
  response: string,
  ipAddress: string
): Promise<VerifiedRegistrationChallenge> {
  return client.request("registration_challenge_verify", {
    token,
    response,
    ip_address: ipAddress
  })
}
