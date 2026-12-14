/**
 * Canonical registry of the 17 official SCP Foundation branches hosted on Wikidot
 * plus the writable JP dummy site (`scpaiueouiuiuiui`).
 *
 * Note: Russian (RU, https://scpfoundation.net/main) is self-hosted outside Wikidot
 * and intentionally excluded from Wikidot mirror ingestion.
 */

export const OFFICIAL_WIKIDOT_BRANCHES = Object.freeze([
  { code: "cn", englishName: "Chinese", nativeName: "中文", siteUnix: "scp-wiki-cn", wikidotOrigin: "https://scp-wiki-cn.wikidot.com" },
  { code: "cs", englishName: "Czech", nativeName: "Česky", siteUnix: "scp-cs", wikidotOrigin: "https://scp-cs.wikidot.com" },
  { code: "de", englishName: "German", nativeName: "Deutsch", siteUnix: "scp-wiki-de", wikidotOrigin: "https://scp-wiki-de.wikidot.com" },
  { code: "en", englishName: "English", nativeName: "English", siteUnix: "scp-wiki", wikidotOrigin: "https://scp-wiki.wikidot.com" },
  { code: "es", englishName: "Spanish", nativeName: "Español", siteUnix: "lafundacionscp", wikidotOrigin: "https://lafundacionscp.wikidot.com" },
  { code: "fr", englishName: "French", nativeName: "Français", siteUnix: "fondationscp", wikidotOrigin: "https://fondationscp.wikidot.com" },
  { code: "id", englishName: "Indonesian", nativeName: "Bahasa Indonesia", siteUnix: "scp-id", wikidotOrigin: "https://scp-id.wikidot.com" },
  { code: "int", englishName: "International Collaborations", nativeName: "International", siteUnix: "scp-int", wikidotOrigin: "https://scp-int.wikidot.com" },
  { code: "it", englishName: "Italian", nativeName: "Italiano", siteUnix: "fondazionescp", wikidotOrigin: "https://fondazionescp.wikidot.com" },
  { code: "jp", englishName: "Japanese", nativeName: "日本語", siteUnix: "scp-jp", wikidotOrigin: "https://scp-jp.wikidot.com" },
  { code: "ko", englishName: "Korean", nativeName: "한국어", siteUnix: "scpko", wikidotOrigin: "https://scpko.wikidot.com" },
  { code: "pl", englishName: "Polish", nativeName: "Polski", siteUnix: "scp-pl", wikidotOrigin: "https://scp-pl.wikidot.com" },
  { code: "pt-br", englishName: "Portuguese", nativeName: "Português", siteUnix: "scp-pt-br", wikidotOrigin: "https://scp-pt-br.wikidot.com" },
  { code: "th", englishName: "Thai", nativeName: "ภาษาไทย", siteUnix: "scp-th", wikidotOrigin: "https://scp-th.wikidot.com" },
  { code: "ua", englishName: "Ukrainian", nativeName: "Українська", siteUnix: "scp-ukrainian", wikidotOrigin: "https://scp-ukrainian.wikidot.com" },
  { code: "vn", englishName: "Vietnamese", nativeName: "Tiếng Việt", siteUnix: "scp-vn", wikidotOrigin: "https://scp-vn.wikidot.com" },
  { code: "zh-tr", englishName: "Traditional Chinese", nativeName: "繁體中文", siteUnix: "scp-zh-tr", wikidotOrigin: "https://scp-zh-tr.wikidot.com" },
]);

export const JP_DUMMY_SITE_UNIX = "scpaiueouiuiuiui";

export const ALLOWED_MIRROR_SITES = new Set([
  ...OFFICIAL_WIKIDOT_BRANCHES.map((b) => b.siteUnix),
  "sandbox-for-codex",
  JP_DUMMY_SITE_UNIX,
]);

/**
 * Rewrite a Wikidot page or forum permalink (preserving `/forum/t-<id>/<slug>#post-<id>`)
 * to its corresponding Wikijump mirror origin.
 */
export function rewriteWikidotUrlToWikijump(wikidotUrl, wikijumpOriginBySiteUnix) {
  const parsed = new URL(wikidotUrl);
  const hostMatch = /^([a-z0-9-]+)\.wikidot\.com$/i.exec(parsed.hostname);
  if (!hostMatch) {
    throw new Error(`Unsupported non-Wikidot host: ${parsed.hostname}`);
  }
  const siteUnix = hostMatch[1].toLowerCase();
  const targetOrigin = wikijumpOriginBySiteUnix[siteUnix];
  if (!targetOrigin) {
    throw new Error(`No Wikijump mirror origin configured for site: ${siteUnix}`);
  }
  const target = new URL(targetOrigin);
  target.pathname = parsed.pathname;
  target.search = parsed.search;
  target.hash = parsed.hash;
  return target.toString();
}
