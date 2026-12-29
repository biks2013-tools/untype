//! Port of Sources/untype-input-helper/main.swift

use std::io::Read as _;

use untype_mac::focused_input_helper::FocusedInputHelperMain;

fn main() {
    let mut input_data = Vec::new();
    // Swift's `readDataToEndOfFile` gives what it could read.
    let _ = std::io::stdin().lock().read_to_end(&mut input_data);
    let arguments: Vec<String> =
        std::env::args_os().skip(1).map(|argument| argument.to_string_lossy().into_owned()).collect();
    let run = FocusedInputHelperMain::run(&arguments, &input_data);
    println!("{}", FocusedInputHelperMain::encode_result(&run.result));
    std::process::exit(run.exit_code.raw_value());
}
