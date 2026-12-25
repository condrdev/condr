// Which site this build is: condr.dev follows the latest release, built from its tag, and
// next.condr.pages.dev follows main, the nightly's docs. website.yml sets
// CONDR_SITE_CHANNEL=next for the second; a local build is the release site.
export const nightly = process.env.CONDR_SITE_CHANNEL === "next";

export const nightlyBanner: Record<string, string> = {
  en: 'These docs follow the nightly build and may describe what the latest release does not have yet. For the release, see <a href="https://condr.dev/docs/start/getting-started/">condr.dev</a>.',
  "zh-CN": '这里是 nightly 版的文档，可能写到了最新正式版还没有的功能。正式版文档见 <a href="https://condr.dev/zh-cn/docs/start/getting-started/">condr.dev</a>。',
  "zh-TW": '這裡是 Nightly 版的網站，可能寫到最新正式版還沒有的功能。正式版請見 <a href="https://condr.dev/zh-tw/">condr.dev</a>。',
  ja: 'このサイトはNightly版の内容です。最新の正式版にまだない機能が載っていることがあります。正式版は<a href="https://condr.dev/ja/">condr.dev</a>をご覧ください。',
};
