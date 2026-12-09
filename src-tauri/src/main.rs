// Pe Windows, în release, nu deschidem o fereastră de consolă lângă aplicație.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    natrix_lib::run()
}
