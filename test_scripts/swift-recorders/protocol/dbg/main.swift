import Foundation
let m = MarkerConfig(commandPhrase: "command", sectionEndPhrase: "/send", sectionEndAliases: ["τέλος"], sectionCancelPhrase: "command cancel", literalNextPhrase: "literal phrase")
let sm = VoiceCommandStateMachine(markers: m, initialOperators: OperatorState(refine: false, translate: false, clipboard: false, input: false), translationPolicy: .opposite)
print(sm.processFinal(CommandLine.arguments[1]))
