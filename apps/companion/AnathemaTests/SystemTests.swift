import Testing

@Suite struct SystemTests {
    @Test func driversOffAndOnWithAndWithoutRestart() {
        for pc in Preset.all {
            let demo = Demo(pc)
            for part in demo.parts where part.canTurnOff {
                demo.driversOff.insert(part.name)
                #expect(demo.driversNeedRestart)
                #expect(demo.part(part.name)?.works == part.works, "\(pc.name): off before the restart")
                demo.driversOff.remove(part.name)
                #expect(!demo.driversNeedRestart, "back again, nothing to restart for")
                demo.driversOff.insert(part.name)
                demo.restarted()
                #expect(demo.part(part.name)?.works == .off && !demo.driversNeedRestart)
                #expect(demo.headline != "Everything's working" && demo.fullReport.contains("Turned off: "))
                demo.driversOff.remove(part.name)
                demo.restarted()
                #expect(demo.part(part.name)?.works == part.works)
            }
        }
    }

    @Test func whichSystemStartsInEveryCombinationAndWhenOneGoes() {
        let all = ["Windows", "Linux", "OpenCore"]
        let sets: [[String]] = [[], ["Windows"], ["Linux"], ["Windows", "Linux"], all]
        for before in sets {
            for after in sets {
                let demo = Demo()
                demo.otherSystems = before
                for chosen in demo.startChoices {
                    demo.otherSystems = before
                    demo.startWith = chosen
                    demo.restartInto = before.first
                    demo.otherSystems = after
                    #expect(demo.startChoices.contains(demo.startWith), "\(before) -> \(after): starts \(demo.startWith)")
                    #expect(!after.isEmpty || demo.startWith == "macOS", "only macOS is there, and it says \(demo.startWith)")
                    #expect(demo.restartInto.map { after.contains($0) } ?? true, "asks to restart into \(demo.restartInto ?? "") which is gone")
                }
            }
        }
    }

    @Test func aPageThatGoesAwayIsLeft() {
        let demo = Demo()
        let gone = Page.question("Windows doesn't come up any more")
        demo.go(.help); demo.go(gone); demo.go(.general)
        demo.go(gone)
        demo.otherSystems = []
        #expect(demo.page == .help, "an empty page: \(demo.page.title)")
        while !demo.before.isEmpty {
            demo.stepBack()
            #expect(demo.page != gone)
        }
        while !demo.after.isEmpty {
            demo.stepForward()
            #expect(demo.page != gone)
        }
    }

    @Test func fixingOnAQuestionPageFixes() {
        let demo = Demo()
        demo.situation = .problem
        #expect(demo.broken?.name == "Sound" && demo.notices.contains { $0.title == "Sound Isn't Working" })
        demo.fix(demo.questions.first { $0.title == "There's no sound" }!)
        #expect(demo.broken == nil && demo.headline == "Your PC is ready to use")
    }

    @Test func everyQuestionHasAPageAndItsButtonLeadsSomewhere() {
        for pc in Preset.all {
            let demo = Demo(pc)
            for question in demo.questions {
                demo.go(.question(question.title))
                #expect(demo.page.row == .help && !question.answer.isEmpty)
                if case .open(let page) = question.action { demo.go(page); #expect(demo.page == page) }
            }
        }
    }

    @Test func backAndForwardThroughFiftyPages() {
        let demo = Demo(Preset.named("Gigabyte Z390"))
        var seen = [demo.page]
        var i = 0
        while seen.count < 51 {
            let page = demo.allPages[(i * 7) % demo.allPages.count]
            i += 1
            demo.go(page)
            if page != seen.last { seen.append(page) }
        }
        demo.go(demo.page)                                  // the same page again is no new step
        #expect(demo.before.count == 50)
        for page in seen.dropLast().reversed() { demo.stepBack(); #expect(demo.page == page) }
        demo.stepBack()
        #expect(demo.page == .yourPC && demo.before.isEmpty)
        for page in seen.dropFirst() { demo.stepForward(); #expect(demo.page == page) }
        demo.stepForward()
        #expect(demo.after.isEmpty)
        demo.stepBack(); demo.go(.general)
        #expect(demo.after.isEmpty, "a new page forgets the way forward")
    }

    /// What search lists is on the page it leads to.
    @Test func searchLeadsOnlyToThingsThatAreThere() {
        for pc in Preset.all + [Preset.named("Everything Works")] {
            let demo = Demo(pc)
            let listed = Set(demo.found("e").map(\.thing) + demo.found("a").map(\.thing) + demo.found("i").map(\.thing) + demo.found("o").map(\.thing))
            #expect(listed.contains("Temperature") == (pc.temperature != nil), "\(pc.name): Temperature")
            #expect(listed.contains("Restart into another system") == !pc.systems.isEmpty, "\(pc.name): restart into another")
            #expect(listed.contains("Which system starts") == !pc.systems.isEmpty, "\(pc.name): which system starts")
            let graphics = demo.parts.filter { $0.name.hasPrefix("Graphics") }
            #expect(listed.contains("Slow animations and games") == graphics.contains { $0.works != .works }, "\(pc.name): slow graphics")
            for one in demo.found("") {
                #expect(demo.allPages.contains(one.page))
                if let path = one.page.path(to: one.thing) { #expect(!path.isEmpty) }
            }
        }
    }

    @Test func everyWordOfEveryPageAndThingFindsIt() {
        let demo = Demo()
        for page in demo.allPages {
            for thing in [page.title] + demo.things(on: page) {
                for word in thing.split(separator: " ") {
                    #expect(demo.found(String(word).uppercased()).contains { $0.page == page && $0.thing == thing }, "\(word) does not find \(thing)")
                }
            }
        }
        #expect(demo.found("zzzz").isEmpty)
    }

    /// A driver for one maker's graphics is not offered on another's.
    @Test func newDriversAreOnlyOfferedWhereTheyWouldHelp() {
        for pc in Preset.all {
            let demo = Demo(pc)
            for part in demo.parts {
                for driver in demo.driversToTry(for: part) where driver.name == "Faster Graphics" {
                    #expect(part.model.contains("Intel"), "\(pc.name): an Intel driver for \(part.model)")
                }
            }
        }
        let intel = Demo(Preset.named("Dell OptiPlex 9020"))
        #expect(intel.driversToTry(for: intel.part("Graphics")!).map(\.name) == ["Faster Graphics"])
    }
}
