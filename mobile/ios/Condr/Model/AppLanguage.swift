import Observation
import SwiftUI

/// The language the app speaks (ADR 0114): the phone's, or the one picked in Settings. The
/// pick is iOS's own per-app language, which its Settings app shows and changes too.
@Observable
@MainActor
final class AppLanguage {
    static let shared = AppLanguage()
    /// Each by its own name, so someone who cannot read the one shown finds theirs.
    static let choices = [
        ("en", "English"), ("zh-Hans", "简体中文"), ("zh-Hant", "繁體中文"), ("ja", "日本語"),
    ]

    /// The language picked, or none to follow the phone.
    var chosen: String? {
        didSet {
            UserDefaults.standard.set(chosen.map { [$0] }, forKey: Locale.pickKey)
            locale = .spoken
        }
    }
    /// What the views read their text in; iOS itself only looks again at the next launch.
    private(set) var locale = Locale.spoken

    private init() {
        chosen = Locale.picked.map(Locale.spoken(of:))
    }
}

extension Locale {
    nonisolated fileprivate static let pickKey = "AppleLanguages"

    /// The pick, from the app's own defaults alone: a plain read answers with the phone's
    /// languages when there is none.
    nonisolated fileprivate static var picked: [String]? {
        Bundle.main.bundleIdentifier
            .flatMap { UserDefaults.standard.persistentDomain(forName: $0) }?[pickKey] as? [String]
    }

    nonisolated static var spoken: Locale {
        Locale(identifier: spoken(of: picked ?? preferredLanguages))
    }

    /// Which of the app's languages someone who reads these is best served by.
    nonisolated static func spoken(of languages: [String]) -> String {
        Bundle.preferredLocalizations(
            from: Bundle.main.localizations, forPreferences: languages
        ).first ?? "en"
    }
}

extension View {
    func inAppLanguage() -> some View { modifier(InAppLanguage()) }
}

private struct InAppLanguage: ViewModifier {
    func body(content: Content) -> some View {
        content.environment(\.locale, AppLanguage.shared.locale)
    }
}

/// Text for what is not a view, in the app's language as it is now.
nonisolated func localized(_ words: LocalizedStringResource) -> String {
    var words = words
    words.locale = .spoken
    return String(localized: words)
}
