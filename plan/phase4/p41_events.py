p = 'crates/nested/src/events.rs'
s = open(p, encoding='utf-8').read()
start = s.index("//! What a guest's guest is owed")
end = s.index("    /// Records that the guest's guest goes on running")
new = open('.tmp/phase4/p41_events_head.rs', encoding='utf-8').read()
s = s[:start] + new + s[end:]

a = s.index("    /// Tells the guest of what it is owed itself before its guest in `slot`")
b = s.index("    /// Tells the guest of `exit`, which its guest in `slot` never took.")
s = s[:a] + s[b:]

a = s.index("    /// The exit the guest's guest would take now for something the guest is")
b = s.index("    /// The exit the guest's block asks to be told of for an exception on")
s = s[:a] + open('.tmp/phase4/p41_events_fns.rs', encoding='utf-8').read() + s[b:]

marker = "/// The error code an exception's exit reports in its first information field,"
s = s.replace(marker, open('.tmp/phase4/p41_events_free.rs', encoding='utf-8').read() + marker, 1)
open(p, 'w', encoding='utf-8', newline='').write(s)
print('ok')
