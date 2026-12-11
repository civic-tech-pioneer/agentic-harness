// Compiled only in the disposable Harness component.
impl crate::exports::mods::agent::timer_probe::Guest for Export {
    async fn session_firing_keeps_pause() -> bool {
        let mut state = WitState::default();
        let id = "timer-probe";
        let record = agent_kernel::Record {
            id: id.into(),
            owner: "local/probe-owner".into(),
            boot: host_info::generation().unwrap_or(0),
            backend: "openai".into(),
            turn: agent_kernel::Turn::Paused {
                until: Some(u64::MAX),
            },
            deadlines: vec![agent_kernel::Deadline {
                what: "resume".into(),
                at: u64::MAX,
            }],
            ..Default::default()
        };
        record.save(&mut state).expect("seed timer probe");
        <Export as timer_sink::Guest>::fired(format!("s/{id}")).await;
        agent_kernel::Record::load(&mut state, id)
            .is_some_and(|rec| matches!(rec.turn, agent_kernel::Turn::Paused { .. }))
    }

    async fn seed_drain_owed() {
        let mut state = WitState::default();
        agent_kernel::Record {
            id: "read-probe".into(),
            owner: caller::identity().unwrap_or_default(),
            boot: host_info::generation().unwrap_or(0),
            ..Default::default()
        }
        .save(&mut state)
        .expect("seed read probe");
        let mut slots = agent_kernel::active::Slots::load(&mut state);
        slots.drain_owed = true;
        slots.save(&mut state).expect("seed owed drain");
    }

    async fn drain_owed() -> bool {
        agent_kernel::active::Slots::load(&mut WitState::default()).drain_owed
    }
}
