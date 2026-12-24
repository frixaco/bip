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
        recognizer.languageConstraints = await availability.supportedLanguages.compactMap {
            $0.languageCode.map { NLLanguage(rawValue: $0.identifier) }
        }
        recognizer.processString(text)
        guard let detected = recognizer.dominantLanguage else {
            return reply(context, false, "Couldn’t identify the language")
        }
        let source = Locale.Language(identifier: detected.rawValue)
        if source.languageCode == target.languageCode {
            return reply(context, true, text)
        }
        switch await availability.status(from: source, to: target) {
        case .installed:
            let session = TranslationSession(installedSource: source, target: target)
            do {
                let answer = try await session.translate(text)
                reply(context, true, answer.targetText)
            } catch {
                reply(context, false, "Couldn’t translate on this Mac")
            }
        case .supported:
            reply(context, false, "Download both languages in Language & Region")
        default:
            reply(context, false, "This Mac can’t translate that language pair")
        }
    }
}
