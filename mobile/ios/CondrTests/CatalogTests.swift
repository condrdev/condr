import Foundation
import Testing

@testable import Condr

/// The String Catalogs as they are in the repository (ADR 0114).
struct CatalogTests {
    private final class Token {}

    private struct Catalog: Decodable {
        struct Entry: Decodable {
            struct Localization: Decodable {
                struct Unit: Decodable { let value: String }
                /// None in English where a count picks the text, which the key gives then.
                let stringUnit: Unit?
            }
            let shouldTranslate: Bool?
            let localizations: [String: Localization]?
        }
        let strings: [String: Entry]
    }

    @Test(arguments: ["Localizable", "InfoPlist"])
    func everyMessageIsInEveryLanguage(name: String) throws {
        let file = try #require(
            Bundle(for: Token.self).url(
                forResource: name, withExtension: "xcstrings", subdirectory: "Resources"))
        let catalog = try JSONDecoder().decode(Catalog.self, from: Data(contentsOf: file))
        for (key, entry) in catalog.strings where entry.shouldTranslate != false {
            let english = entry.localizations?["en"]?.stringUnit?.value ?? key
            for (language, _) in AppLanguage.choices where language != "en" {
                let text = try #require(
                    entry.localizations?[language]?.stringUnit?.value,
                    "no \(language) text for \(key.debugDescription)")
                #expect(
                    arguments(text) == arguments(english),
                    "\(language) arguments differ: \(key.debugDescription)")
            }
        }
    }

    @Test func aPhonesLanguagesPickTheAppsOwn() {
        #expect(Locale.spoken(of: ["zh-Hant-HK", "en-HK"]) == "zh-Hant")
        #expect(Locale.spoken(of: ["zh-Hans-CN"]) == "zh-Hans")
        #expect(Locale.spoken(of: ["ko-KR", "ja-JP"]) == "ja")
        #expect(Locale.spoken(of: ["ko-KR"]) == "en")
    }

    /// `%@` and `%lld`, in the order the arguments are given.
    private func arguments(_ text: String) -> [String] {
        text.matches(of: /%(?:(\d+)\$)?(@|lld)/).enumerated()
            .map { index, match in "\(match.1.map(String.init) ?? "\(index + 1)")\(match.2)" }
            .sorted()
    }
}
