use super::*;
use untype::design::*;
/// Prints the frames of the symbols the buttons show.
pub fn run(window: &mut Window, cx: &mut App) {
    for (name, size) in [("doc.on.doc", 13.0), ("square.and.arrow.down", 13.0), ("trash", 13.0), ("arrow.clockwise", 11.0), ("lock.shield", 11.0), ("gearshape", 11.0), ("rectangle.compress.vertical", 11.0), ("sun.max", 11.0), ("moon.fill", 11.0), ("lock.shield", 13.0),("chevron.right",9.0),("chevron.right",10.0)] {
        if let Some(b) = symbol_bitmap(name, SystemFont::system(size), WHITE, 2.0, cx) {
            println!("METRIC {name} {size} frame {:?} baseline_from_bottom {} above {} measured {}", b.frame, b.baseline_from_bottom, b.frame.1 - b.baseline_from_bottom, b.frame_is_measured);
        }
    }
    let _ = window;
}
