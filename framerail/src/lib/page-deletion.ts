export type DeletionDecision = "approve" | "withdraw" | "reject"

export interface PageDeletePermission {
  can_delete: boolean
  staff_override: boolean
  consensus: {
    author_count: number
    approval_count: number
    approved: boolean
  } | null
}

export function deletionControls({
  consensus,
  can_delete,
  staff_override
}: PageDeletePermission) {
  return {
    canOpen: can_delete || !!consensus,
    canDelete: can_delete,
    override: staff_override,
    canReject: !!consensus && !consensus.approved && consensus.approval_count > 0,
    action: !consensus
      ? null
      : consensus.approved
        ? "withdraw"
        : consensus.approval_count
          ? "approve"
          : "request"
  } as const
}
