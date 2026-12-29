for t in [" \u{94d}क","a\u{94d}क","\u{94d}क","अ\u{94d}क","क\u{94d}क"] { print(t.unicodeScalars.map{String($0.value,radix:16)}, t.count) }
