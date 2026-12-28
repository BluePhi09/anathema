import Testing

@Suite struct UpdateTests {
    let names = ["macOS", "Boot Loader", "Start Menu", "Drivers", "Anathema App"]

    @Test func everyUpdateOnItsOwnAndWithWhatGoesWithIt() async {
        for name in names {
            let demo = Demo()
            let chosen = demo.goesWith(component(demo, name))
            let together = ["macOS", "Boot Loader", "Drivers"]
            #expect(chosen.map(\.name) == (together.contains(name) ? together : [name]))
            demo.startUpdate(chosen)
            demo.go(.help)                                  // looking at another page meanwhile
            if chosen.contains(where: \.restarts) {
                await until("\(name) ready") { demo.updateStep == .ready }
                #expect(demo.notices.map(\.title) == ["Restart to Update"])
                #expect(component(demo, name).installed != component(demo, name).newest, "not before the restart")
                demo.finishUpdate()
            } else {
                await until("\(name) done") { demo.updating.isEmpty && demo.updateStep == .waiting }
            }
            #expect(demo.page == .help)
            for part in chosen { #expect(component(demo, part.name).installed == component(demo, part.name).newest) }
            #expect(demo.updates.count == 5 - chosen.count)
        }
    }

    @Test func updateAllThenNothingIsLeft() async {
        let demo = Demo()
        demo.startUpdate(demo.updates)
        await until("ready") { demo.updateStep == .ready }
        demo.finishUpdate()
        #expect(demo.updates.isEmpty && demo.notices.isEmpty)
        #expect(demo.version == "0.1.3" && demo.macOS == "27.4")
        #expect(demo.saves.count == 3 && demo.saves[0].name == "Before the update to 0.1.3" && demo.saves[0].version == "0.1.2")
    }

    /// A second update while one runs is not taken, also when it comes before the first has drawn anything.
    @Test func anUpdateWhileAnotherRunsIsNotTaken() async {
        let demo = Demo()
        demo.startUpdate([component(demo, "Start Menu")])
        demo.startUpdate([component(demo, "Anathema App")])
        #expect(demo.updating == ["Start Menu"])
        #expect(demo.updateStep != .waiting, "the other buttons are off at once")
        await until("ready") { demo.updateStep == .ready }
        demo.startUpdate(demo.updates)
        #expect(demo.updating == ["Start Menu"])
    }

    @Test func offlineInTheMiddleAndAfter() async {
        let demo = Demo()
        demo.startUpdate(demo.updates)
        demo.situation = .offline
        #expect(demo.updates.isEmpty)
        await until("ready") { demo.updateStep == .ready }
        // what is downloaded can be finished without internet, and the page must say so
        #expect(demo.updatesTop == .restart)
        #expect(demo.notices.map(\.title) == ["Restart to Update"])
        demo.finishUpdate()
        #expect(demo.updateStep == .waiting && demo.updatesTop == .offline)
    }

    @Test func goingBackWhileAnUpdateRunsStopsIt() async {
        for waitForReady in [false, true] {
            let demo = Demo()
            demo.startUpdate(demo.updates)
            if waitForReady { await until("ready") { demo.updateStep == .ready } }
            demo.goBack(to: demo.saves[0])
            try? await Task.sleep(for: .seconds(4))
            #expect(demo.updateStep == .waiting && demo.updating.isEmpty, "the stopped update came back: \(demo.updateStep)")
            #expect(demo.version == "0.1.1")
        }
    }

    @Test func goingBackToEverySaveAndUpdatingAgain() async {
        let demo = Demo()
        for _ in 0..<5 { demo.saveNow() }
        #expect(demo.saves.count == 7)
        for save in demo.saves {
            demo.goBack(to: save)
            #expect(demo.version == save.version)
            #expect(demo.updates.contains { $0.name == "Boot Loader" })
            demo.startUpdate(demo.updates)
            await until("ready") { demo.updateStep == .ready }
            demo.finishUpdate()
            #expect(demo.updates.isEmpty)
        }
        #expect(demo.saves.count == 14)
        #expect(!demo.savesSize.isEmpty)
    }

    @Test func withNoSaves() {
        let demo = Demo()
        demo.saves = []
        #expect(demo.saves.reduce(0) { $0 + $1.bytes } == 0)
        demo.saveNow()
        #expect(demo.saves.count == 1 && demo.saves[0].name == "Saved by you")
    }

    @Test func checkingAgainTwiceDoesNotStayLoading() async {
        let demo = Demo()
        demo.checkAgain()
        try? await Task.sleep(for: .milliseconds(400))
        demo.checkAgain()                                   // "Check for Updates…" from the menu, a moment later
        #expect(demo.situation == .loading && demo.updatesTop == .loading)
        try? await Task.sleep(for: .seconds(3))
        #expect(demo.situation == .fine)
        demo.situation = .offline
        demo.checkAgain()
        try? await Task.sleep(for: .seconds(2))
        #expect(demo.situation == .offline)
    }
}
