import type { FixtureRpcRequest, RpcParams } from "./context.ts"
import type { IncomingMessage, ServerResponse } from "node:http"

import { fixtureState, hasExactKeys } from "./context.ts"
import { sendRpcError } from "./response.ts"

const MEMBER_SESSION_TOKEN = "fixture-authenticated-session-token"
const TARGET_SESSION_TOKEN = "fixture-contact-target-session-token"
const PAIR_ALPHA_SESSION_TOKEN = "fixture-contact-alpha-session-token"
const PAIR_BETA_SESSION_TOKEN = "fixture-contact-beta-session-token"

const CONTACT_USERS: Record<number, { user_id: number; name: string; slug: string }> = {
  123: { user_id: 123, name: "Rokurokubi", slug: "rokurokubi" },
  6000008: { user_id: 6000008, name: "Fixture Member", slug: "fixture-member" },
  987654: { user_id: 987654, name: "Guest", slug: "guest" },
  987658: { user_id: 987658, name: "Profile Action Probe", slug: "profile-action-probe" },
  987660: { user_id: 987660, name: "Contact Pair Alpha", slug: "contact-pair-alpha" },
  987661: { user_id: 987661, name: "Contact Pair Beta", slug: "contact-pair-beta" }
}

const actorUserId = (request: IncomingMessage) => {
  const token = request.headers["x-deepwell-session-token"]
  if (token === MEMBER_SESSION_TOKEN) return 6000008
  if (token === TARGET_SESSION_TOKEN) return 987658
  if (token === PAIR_ALPHA_SESSION_TOKEN) return 987660
  if (token === PAIR_BETA_SESSION_TOKEN) return 987661
  return undefined
}

const userView = (userId: number) => CONTACT_USERS[userId]

const relationView = (relation: RpcParams, viewerUserId: number) => {
  const counterpart =
    relation.relation_type === "request"
      ? relation.dest_id === viewerUserId
        ? relation.from_id
        : relation.dest_id
      : relation.dest_id === viewerUserId
        ? relation.from_id
        : relation.dest_id
  return {
    relation_id: relation.relation_id,
    created_at: relation.created_at,
    user: userView(counterpart)
  }
}

const findRelation = (relationId: number) =>
  fixtureState.contactRelations.find((relation) => relation.relation_id === relationId)

const removeRelation = (relationId: number) => {
  fixtureState.contactRelations = fixtureState.contactRelations.filter(
    (relation) => relation.relation_id !== relationId
  )
}

const createRelation = (
  relationType: "contact" | "request",
  destId: number,
  fromId: number
) => {
  const relation = {
    relation_id: fixtureState.nextContactRelationId++,
    relation_type: relationType,
    dest_id: destId,
    from_id: fromId,
    created_at: "2026-01-03T00:00:00Z"
  }
  fixtureState.contactRelations.push(relation)
  return relation
}

export const handleContactRpc = ({
  rpcRequest,
  request,
  response
}: {
  rpcRequest: FixtureRpcRequest
  request: IncomingMessage
  response: ServerResponse
}) => {
  if (!rpcRequest.method?.startsWith("contact_")) return undefined
  const actor = actorUserId(request)
  if (actor === undefined) return undefined

  if (rpcRequest.method === "contact_list") {
    const relations = fixtureState.contactRelations.filter(
      (relation) => relation.dest_id === actor || relation.from_id === actor
    )
    const contacts = relations.filter((relation) => relation.relation_type === "contact")
    const requests = relations.filter((relation) => relation.relation_type === "request")
    return {
      result: {
        contacts: contacts.map((relation) => relationView(relation, actor)),
        incoming_requests: requests
          .filter((relation) => relation.dest_id === actor)
          .map((relation) => relationView(relation, actor)),
        outgoing_requests: requests
          .filter((relation) => relation.from_id === actor)
          .map((relation) => relationView(relation, actor))
      }
    }
  }

  if (rpcRequest.method === "contact_request_send") {
    if (!hasExactKeys(rpcRequest.params, ["user_id"])) return undefined
    const targetUserId = rpcRequest.params.user_id
    if (targetUserId === 987659) {
      sendRpcError(response, rpcRequest.id, 4115, "Contact target unavailable")
      return { responded: true }
    }
    if (!userView(targetUserId) || targetUserId === actor) {
      sendRpcError(response, rpcRequest.id, 4000, "Invalid contact target")
      return { responded: true }
    }
    const relation = createRelation("request", targetUserId, actor)
    return { result: relationView(relation, actor) }
  }

  if (!hasExactKeys(rpcRequest.params, ["relation_id"])) return undefined
  const relationId = rpcRequest.params.relation_id
  const relation = findRelation(relationId)
  if (!relation) {
    sendRpcError(response, rpcRequest.id, 4000, "Contact relation not found")
    return { responded: true }
  }

  if (rpcRequest.method === "contact_request_accept") {
    if (relation.relation_type !== "request" || relation.dest_id !== actor) {
      sendRpcError(response, rpcRequest.id, 3106, "Permission denied")
      return { responded: true }
    }
    removeRelation(relationId)
    const contact = createRelation("contact", relation.dest_id, relation.from_id)
    return { result: relationView(contact, actor) }
  }

  if (rpcRequest.method === "contact_request_decline") {
    if (relation.relation_type !== "request" || relation.dest_id !== actor) {
      sendRpcError(response, rpcRequest.id, 3106, "Permission denied")
      return { responded: true }
    }
    removeRelation(relationId)
    return { result: true }
  }

  if (rpcRequest.method === "contact_request_cancel") {
    if (relation.relation_type !== "request" || relation.from_id !== actor) {
      sendRpcError(response, rpcRequest.id, 3106, "Permission denied")
      return { responded: true }
    }
    removeRelation(relationId)
    return { result: true }
  }

  if (rpcRequest.method === "contact_remove") {
    if (
      relation.relation_type !== "contact" ||
      (relation.dest_id !== actor && relation.from_id !== actor)
    ) {
      sendRpcError(response, rpcRequest.id, 3106, "Permission denied")
      return { responded: true }
    }
    removeRelation(relationId)
    return { result: true }
  }

  return undefined
}

export const resetContacts = () => {
  fixtureState.contactRelations = []
  fixtureState.nextContactRelationId = 8_100_000
}
