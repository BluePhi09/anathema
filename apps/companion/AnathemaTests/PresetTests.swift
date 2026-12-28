import Testing

@Suite struct PresetTests {
    @Test func thereAreAtLeastThirtyPCs() {
        #expect(Preset.all.count >= 30)
        #expect(Set(Preset.all.map(\.name)).count == Preset.all.count)
        #expect(Set(Preset.all.map(\.kind)).count == PCKind.allCases.count)
    }

    @Test func everyPartHasItsOwnNameAndPage() { for pc in Preset.all {
        let demo = Demo(pc)
        let names = demo.parts.map(\.name)
        #expect(Set(names).count == names.count, "\(pc.name): two parts share a name: \(names)")
        let rows = demo.sidebar.flatMap(\.self)
        #expect(Set(rows).count == rows.count, "two rows share a page")
        // every part is reached from its own page, and has its own model there
        for part in demo.parts where part.name != "Processor" {
            demo.go(.part(part.name))
            #expect(demo.part(part.name)?.model == part.model)
        }
    } }

    @Test func theWordsFollowFromTheParts() { for pc in Preset.all {
        let demo = Demo(pc)
        if let broken = demo.broken { #expect(demo.headline == "\(broken.name) isn't working") }
        else if demo.limited.isEmpty { #expect(demo.headline == "Everything's working") }
        else { #expect(demo.headline == "Your PC is ready to use") }
        #expect(demo.working.count + demo.limited.count == demo.parts.count)
        #expect(demo.startChoices.contains(demo.startWith))
        #expect(demo.fullReport.contains(pc.processor) && demo.report.contains(pc.name))
        // no line in the report for what this PC doesn't tell
        #expect(demo.fullReport.contains("temperature") == (pc.temperature != nil))
        // every question has a page, and is asked about each system that is there
        #expect(demo.questions.count == 3 + pc.systems.count)
        #expect(Set(demo.questions.map(\.title)).count == demo.questions.count)
    } }
}
