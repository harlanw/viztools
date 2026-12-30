use logic::*;
fn main() {
    locations();
    let row = Row { id: render(4_u32) };
    let count = Count { id: 7 };
    println!("{} {} {}", read(&row), number(&count), render(-9_i16));
}
