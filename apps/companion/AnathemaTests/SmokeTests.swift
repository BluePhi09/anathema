import Testing

@Suite struct SmokeTests {
    @Test func theDemoStartsOnYourPC() { #expect(Demo().page == .yourPC) }
}
