# The Interface Speaks Four Languages, on the Phone Too

Status: accepted 2026-12-25. Extends ADR 0066 to Traditional Chinese, Japanese and the Companion.

condr.dev reads in English, Simplified Chinese, Traditional Chinese and Japanese, and leads to a desktop that spoke the first two and a phone that spoke only the first. Now all of it speaks the four.

**Traditional Chinese is Taiwan's.** One text, `zh-TW` on the desktop and `zh-Hant` on the phones, also serves Hong Kong and Macau, whose readers read it better than Simplified or English. A reader of any other language still gets English.

**The same words stay in English everywhere.** ADR 0066's list, the concepts and the Agent states, holds for Traditional Chinese, Japanese and the phones, so a phone's "Needs you" is the desktop's and the website's. A sentence that only uses the words is translated: a banner says `Claude Code 需要你`, a list is headed `Needs you`. The phones' own Failed and Not reporting are states too. The names of keys, and error text relayed from the shared library, Condr Cloud or the system, stay as they came. `CONTEXT.md` lists the terms of each language.

**Each language is written, not converted.** Traditional Chinese is not Simplified in other characters, and Japanese is not made from Chinese: both are written from the English, in the words Taiwan's and Japan's developers know from macOS and VS Code.

**The phones use their platforms' catalogs.** iOS has `Localizable.xcstrings`, keyed by the English text as SwiftUI does it, and `InfoPlist.xcstrings` for the permission prompts; a key is a name of its own only where one English word needs two translations, `status.done` and `folder.up`. Android has `values/strings.xml` and one `values-…` folder for each language. The two apps share their wording, and what quotes the desktop, such as "Settings › Pair device", uses the desktop's own translation.

**The phones follow the system, and Settings has a Language row.** Both write the platform's own per-app language rather than a preference of Condr's, so iOS's and Android's Settings show the same choice and change it too, and the title of a push follows it.

- Android 13 and later keep it in `LocaleManager`, which makes the Activity again at once. Android 10 to 12 have no such setting, and AndroidX's stand-in needs AppCompat, which the app does not have; there it follows the system and the row is not shown.
- iOS keeps it as `AppleLanguages` in the app's defaults and reads it only at launch. The app sets SwiftUI's `locale` from it as well, so a change shows at once without a restart; the tabs are built anew for it, since a navigation title keeps the language it was first shown in. What UIKit draws by itself, such as the text menu, follows at the next launch.

**Checks.** `i18n.rs` holds every desktop message to all four languages and to the English text's placeholders. `CatalogTests` does so for the iPhone, and CI fails when the app uses a text its catalog lacks. Android's lint fails on a missing translation or a different placeholder. The iPhone's tests run in English whatever the simulator speaks.

Not translated: the `condr` CLI, the demo's sample terminals and the store listings.
