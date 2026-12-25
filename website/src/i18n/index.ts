// The home and download pages' languages: one JSON file each, shaped as en.json. The docs have
// their own (Starlight), in English and Simplified Chinese only.
import en from "./en.json";
import zhCn from "./zh-cn.json";
import zhTw from "./zh-tw.json";
import ja from "./ja.json";
import dots from "./dots.json";

export type Text = typeof en;
export interface Locale {
  /** The first segment of its pages' addresses; English has none. */
  path: string;
  lang: string;
  name: string;
  /** Where the docs a reader of this language gets are. */
  docs: string;
  text: Text;
}

export const LOCALES: Locale[] = [
  { path: "", lang: "en", name: "English", docs: "", text: en },
  { path: "zh-cn", lang: "zh-CN", name: "简体中文", docs: "/zh-cn", text: zhCn },
  { path: "zh-tw", lang: "zh-TW", name: "繁體中文", docs: "/zh-cn", text: zhTw },
  { path: "ja", lang: "ja", name: "日本語", docs: "", text: ja },
];

/** A page's address in a language: `/download/`, `/ja/download/`. */
export const localePath = (l: Locale, page: string) => (l.path ? `/${l.path}${page}` : page);

export const getStaticPaths = () => LOCALES.map((locale) => ({ params: { locale: locale.path || undefined }, props: { locale } }));

// Nothing type-checks the build, so a missing message, a lost placeholder or a headline character
// the language's dot font lacks stops it here.
const walk = (o: object, at = ""): [string, string][] => Object.entries(o).flatMap(([k, v]) => (typeof v === "string" ? [[at + k, v]] : walk(v, `${at}${k}.`)));
const marks = (s = "") => (s.match(/\{\w+\}|<\/?a>/g) ?? []).sort().join();
const source = walk(en);
for (const { path, text } of LOCALES.slice(1)) {
  const own = new Map(walk(text));
  for (const [key, s] of source) if (!own.get(key) || marks(own.get(key)) !== marks(s)) throw new Error(`src/i18n/${path}.json: ${key} is missing or lost a placeholder`);
  if (own.size !== source.length) throw new Error(`src/i18n/${path}.json has messages en.json does not`);
  const headlines = [...own].filter(([key]) => key.endsWith("headline")).map(([, s]) => s);
  const missing = [...headlines.join("")].filter((c) => c > "\u2fff" && !(dots as Record<string, string>)[path]?.includes(c));
  if (missing.length) throw new Error(`public/fonts/dots-${path}.woff2 lacks ${missing.join("")}: run script/dots-font.py`);
}
