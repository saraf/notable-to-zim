// This file simply imports and runs the main function from the main module
// The actual implementation is in the import_notable.rs artifact above

mod import_notable;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    import_notable::main()
}
