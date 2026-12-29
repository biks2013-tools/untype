import Foundation
import UntypeMac
let arguments = CommandLine.arguments
RecDriver.start(cases: arguments[1], output: arguments[2])
RunLoop.main.run()
