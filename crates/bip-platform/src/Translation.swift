import Foundation
import NaturalLanguage
import Translation

// This initializer never presents download prompts while someone is typing.
@_cdecl("bip_translate")
public func translate(
    _ input: UnsafePointer<CChar>, _ language: UnsafePointer<CChar>, _ context: UInt,
    _ reply: @escaping @convention(c) (UInt, Bool, UnsafePointer<CChar>) -> Void
) {
    let text = String(cString: input)
    let target = Locale.Language(identifier: String(cString: language))
    Task.detached {
        let availability = LanguageAvailability()
        let recognizer = NLLanguageRecognizer()
        recognizer.languageConstraints = await availability.supportedLanguages.map {
            NLLanguage(rawValue: $0.minimalIdentifier)
        }
        recognizer.processString(text)
        guard let detected = recognizer.dominantLanguage else {
            return reply(context, false, "Couldn’t identify the language")
        }
        let source = Locale.Language(identifier: detected.rawValue)
        // Compare full BCP-47 components (language + script + region when requested)
        // so pairs like zh-Hans -> zh-Hant and en-US -> en-GB are still translated.
        let sameLanguage = source.languageCode == target.languageCode
            && source.script == target.script
            && (target.region == nil || source.region == target.region)
        if sameLanguage {
            return reply(context, true, text)
        }
        switch await availability.status(from: source, to: target) {
        case .installed:
            #if compiler(>=6.2)
            let session = TranslationSession(installedSource: source, target: target)
            do {
                let answer = try await session.translate(text)
                reply(context, true, answer.targetText)
            } catch {
                reply(context, false, "Couldn’t translate on this Mac")
            }
            #else
            reply(context, false, "Translation requires macOS 26 SDK")
            #endif
        case .supported:
            reply(context, false, "Download both languages in Language & Region")
        default:
            reply(context, false, "This Mac can’t translate that language pair")
        }
    }
}
