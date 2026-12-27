fn main() {
    // The browser Page installs these private methods in its own realm.
    webidl_codegen::GenerateForCrate();
}
