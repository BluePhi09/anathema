import Testing

@MainActor struct KindTests {
    @Test func aBatteryMeansALaptopOnlyWhenTheChassisSaysNothing() {
        #expect(PCKind(chassis: nil, battery: true) == .laptop && PCKind(chassis: nil) == .unknown)
        #expect(PCKind(chassis: 2, battery: true) == .laptop && PCKind(chassis: 3, battery: true) == .tower)
    }
    @Test func theSidebarLeavesOutWhatIsInBrackets() {
        let pc = Demo()
        pc.customName = "MacBook Pro (14-inch, Nov 2023)"
        #expect(pc.shortName == "MacBook Pro")
        pc.customName = "Dell OptiPlex 9020"
        #expect(pc.shortName == "Dell OptiPlex 9020")
    }
}
