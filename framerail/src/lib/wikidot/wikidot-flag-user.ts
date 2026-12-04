import { showWikidotReadonlyDialog } from "./wikidot-readonly-dialog.ts"

const FLAG_USER_MODULE = "report/FlagUserModule"
const ABUSE_FLAG_ACTION = "AbuseFlagAction"
const ABUSE_FLAG_EVENT = "flagUser"
const SIGN_IN_MESSAGE = "Please create a Wikidot account and/or sign in first"

type FlagUserResponse = {
  status?: string
  message?: string
  body?: unknown
}

type FlagUserRuntimeOptions = {
  document?: Document
  fetchImplementation?: typeof fetch
  showAuthenticationGuard?: () => void
}

const cookieValue = (document: Document, name: string): string | undefined => {
  const prefix = `${name}=`
  for (const part of document.cookie.split(";")) {
    const trimmed = part.trim()
    if (trimmed.startsWith(prefix)) return trimmed.slice(prefix.length)
  }
  return undefined
}

const postConnector = async (
  fetchImplementation: typeof fetch,
  fields: URLSearchParams
): Promise<FlagUserResponse> => {
  const response = await fetchImplementation("/ajax-module-connector.php", {
    method: "POST",
    credentials: "same-origin",
    headers: { "content-type": "application/x-www-form-urlencoded" },
    body: fields.toString()
  })
  return response.json()
}

const connectorFields = (
  document: Document,
  values: Record<string, string>,
  callbackIndex: string
) => {
  const fields = new URLSearchParams(values)
  fields.set("callbackIndex", callbackIndex)
  const token = cookieValue(document, "wikidot_token7")
  if (token) fields.set("wikidot_token7", token)
  return fields
}

const setFlagOptionVisibility = (document: Document, flagged: boolean) => {
  const flag = document.getElementById("flag-user-options-flag")
  const unflag = document.getElementById("flag-user-options-unflag")
  if (flag) flag.style.display = flagged ? "none" : "block"
  if (unflag) unflag.style.display = flagged ? "block" : "none"
}

export const installWikidotFlagUserRuntime = ({
  document = globalThis.document,
  fetchImplementation = fetch,
  showAuthenticationGuard = () => {}
}: FlagUserRuntimeOptions = {}) => {
  if (!document) throw new TypeError("Flag user controls require a document")
  const postAction = (targetUserId: number, flagged: boolean) => {
    const values: Record<string, string> = {
      moduleName: "Empty",
      action: ABUSE_FLAG_ACTION,
      event: ABUSE_FLAG_EVENT,
      targetUserId: String(targetUserId),
      path: document.defaultView?.location.pathname ?? "/"
    }
    if (flagged) values.flag = "yes"
    return postConnector(fetchImplementation, connectorFields(document, values, "1"))
  }

  const setFlag = (event: unknown, targetUserId: number, flagged: boolean) => {
    ;(event as { preventDefault?: () => void } | undefined)?.preventDefault?.()
    if (!Number.isSafeInteger(targetUserId) || targetUserId <= 0) return false
    setFlagOptionVisibility(document, flagged)
    void postAction(targetUserId, flagged).catch(() => {})
    return false
  }

  const flagUser = async (targetUserId: number) => {
    const output = await postConnector(
      fetchImplementation,
      connectorFields(
        document,
        {
          moduleName: FLAG_USER_MODULE,
          targetUserId: String(targetUserId)
        },
        "0"
      )
    )
    if (output.status === "no_permission" && output.message === SIGN_IN_MESSAGE) {
      showAuthenticationGuard()
      return
    }
    if (output.status !== "ok" || typeof output.body !== "string") {
      throw new Error("Flag user request failed")
    }
    showWikidotReadonlyDialog(document, output.body)
    document.getElementById("owindow-1")?.addEventListener(
      "click",
      (event) => {
        const target = event.target
        if (!(target instanceof Element)) return
        const control = target.closest("a.flag-user-abusive, a.unflag-user-ok")
        if (!(control instanceof HTMLAnchorElement)) return
        event.preventDefault()
        event.stopPropagation()
        setFlag(event, targetUserId, control.classList.contains("flag-user-abusive"))
      },
      true
    )
  }

  const globalObject = globalThis as {
    WIKIDOT?: {
      modules?: {
        UserInfoModule?: { listeners?: Record<string, unknown> }
        FlagUserModule?: { listeners?: Record<string, unknown> }
      }
    }
  }
  const wikidot = globalObject.WIKIDOT ?? (globalObject.WIKIDOT = {})
  const modules = wikidot.modules ?? (wikidot.modules = {})
  const userInfoModule = modules.UserInfoModule ?? (modules.UserInfoModule = {})
  const userInfoListeners = (userInfoModule.listeners ??
    (userInfoModule.listeners = {})) as {
    flagUser?: (event: unknown, targetUserId: number) => boolean
  }
  userInfoListeners.flagUser = (event, targetUserId) => {
    ;(event as { preventDefault?: () => void } | undefined)?.preventDefault?.()
    void flagUser(targetUserId).catch(() => {})
    return false
  }
  const flagUserModule = modules.FlagUserModule ?? (modules.FlagUserModule = {})
  const flagUserListeners = (flagUserModule.listeners ??
    (flagUserModule.listeners = {})) as {
    setFlag?: (event: unknown, targetUserId: number, flagged: boolean) => boolean
  }
  flagUserListeners.setFlag = setFlag

  return { flagUser, setFlag }
}

export const activateWikidotFlagUser = (
  targetUserId: number,
  options: FlagUserRuntimeOptions = {}
) => installWikidotFlagUserRuntime(options).flagUser(targetUserId)
