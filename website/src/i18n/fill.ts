/** Puts values into a message's `{name}` placeholders. Apart from index.ts, so the browser loads no language but the page's. */
export const fill = (text: string, values: Record<string, string | number>) => text.replace(/\{(\w+)\}/g, (_, name) => String(values[name]));
