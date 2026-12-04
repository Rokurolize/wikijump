const escapeHtml = (value: string) =>
  value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")

export const FLAG_USER_MODULE_JS_INCLUDE =
  "https://d3g0gp89917ko0.cloudfront.net/v--1e049c54eb7c/common--modules/js/report/FlagUserModule.js"

export function renderWikidotFlagUserModule({
  targetUserId,
  targetUserName,
  flagged
}: {
  targetUserId: number
  targetUserName: string
  flagged: boolean
}): string {
  const name = escapeHtml(targetUserName)
  const flagStyle = flagged
    ? "text-align: center; display: none;"
    : "text-align: center;  "
  const unflagStyle = flagged
    ? "text-align: center;"
    : "text-align: center;display: none;"
  return `<div class="title modal-header">Flag user</div>
<div class="content modal-body">

\t<h1>Is <em>${name}</em> an abusive user?</h1>
\t
\t<p>
        If you think this user violates wikidot.com              <a href="https://www.wikidot.com/legal:terms-of-service" target="_blank">Terms of Service</a>,             posts objectionable content, may offend by his/her actions etc., you can             flag him/her as abusive.              <br/><br/>             No user will be automatically blocked, banned nor removed but the responsible authorities will             be notified about the user and (if necessary) take some action.             <br/><br/>             Click below to toggle the flag.\t</p>
\t
\t<p id="flag-user-options-flag" style="${flagStyle}">
\t\t<span class="flag-user-ok btn btn-success">This user is OK</span> 
\t\t<a href="javascript:;"
\t\tonclick="WIKIDOT.modules.FlagUserModule.listeners.setFlag(event, ${targetUserId}, true)" class="flag-user-abusive btn btn-default">This user is abusive</a>
\t</p>
\t<p id="flag-user-options-unflag" style="${unflagStyle}">
\t\t<a href="javascript:;"
\t\tonclick="WIKIDOT.modules.FlagUserModule.listeners.setFlag(event,${targetUserId}, false)" class="unflag-user-ok btn btn-default">This user is OK</a>
\t\t<span class="unflad-user-abusive btn btn-danger">This user is abusive</span>
\t</p>
\t
</div>
<div class="button-bar modal-footer">
\t<a href="javascript:;" onclick="OZONE.dialog.cleanAll()" class="btn btn-danger">Close this window</a> 
</div>`
}
