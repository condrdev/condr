# The iPhone Companion Is on the App Store at Protocol 1

Status: accepted 2026-12-20. Replaces the release gate ADR 0041 and the roadmap set for the iPhone; Google Play keeps waiting as ADR 0048 left it.

The iPhone Companion is published on the App Store from 0.3.4, at protocol 1, without raising the protocol to 2 or fixing new minimums first. ADR 0041 kept the Companion on TestFlight until the first stable release would make `WatchTerminals` a gated message, so that a store build, which cannot follow the desktop's weekly changes, never fetched every Pane's frames from a Server without it. That case no longer exists: `WatchTerminals` shipped in v0.1.11, and the Companion asks for Condr 0.1.13 or later on each computer it pairs. A change an older peer cannot survive still raises a minimum as ADR 0028 says, and the Companion still shows a protocol refusal on that Device (ADR 0041).

What the store listing says follows what Condr does, and changes with it:

- **Privacy.** The App Privacy answers declare what Condr Cloud keeps for a phone that allows notifications (ADR 0047): its Device id, and the names given to its computers, as Other User Content; both for App Functionality, not linked to the person, not used for tracking. `PrivacyInfo.xcprivacy` declares the same, and the privacy page's Condr Cloud section says it in words. Settings in the app links that page, as App Review asks of every app (Guideline 5.1.1).
- **Where it is sold.** Free, everywhere except France, which the export-compliance answer in `Info.plist` assumes, and mainland China, which needs an ICP filing, a security assessment and an AIGC filing that Condr does not have. For the EU's Digital Services Act the account is a non-trader.
- **Review.** App Review has no computer running Condr, so its notes point to Try Demo on the pairing page, which shows the sample computers and Agents that the screenshots are taken from (`-scene`, 6.3-inch iPhone, dark).

Each Companion release still uploads to TestFlight through `companion.yml` (ADR 0049), and is then submitted in App Store Connect with the same version, released by hand once approved, so the release notes and the store go out together. The build number is the version, so a rejection that needs a new build ships as the next version; one about the listing is fixed in place. The public TestFlight group gets no more builds once the App Store version is out, which saves each release a Beta App Review; condr.dev's `/download/ios`, the READMEs and the docs move from the TestFlight invitation to the App Store then.
