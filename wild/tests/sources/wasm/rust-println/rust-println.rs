// Wild retains more indirect function table entries than `wasm-ld`.
//#DiffIgnore:wasm.table.0.*
// Wild names an imported function after its import name, `wasm-ld` after its symbol. When a
// function has several symbols, such as `__pthread_key_create` and `pthread_key_create`, they also
// pick different ones.
//#DiffIgnore:wasm.name.function.*

fn main() {
    println!("foo");
}
