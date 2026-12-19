//! S598: the owner reads the host-issued identity recorded for its session (TECHNICAL 2.3, 9.3).

use agent_kernel::{FakeHost, Kernel, KernelError, MemState, State};

#[test]
fn s598_owner_only_reads_the_recorded_identity_across_a_restart() {
    let mut state = MemState::new();
    state
        .put("profile/p", br#"{"backend":"claude"}"#.to_vec())
        .unwrap();
    crate::fixture_access::put(&mut state, "access/alice", br#"["p"]"#.to_vec()).unwrap();
    let mut kernel = Kernel::new(state, FakeHost::default());
    let id = kernel
        .start("alice", "k1", "p", "{}", "hello")
        .unwrap()
        .value;
    assert_eq!(id, "s1");
    assert!(matches!(
        kernel.tool_identity("bob", &id),
        Err(KernelError::NotOwner)
    ));
    assert!(matches!(
        kernel.tool_identity("alice", "unknown"),
        Err(KernelError::UnknownSession(_))
    ));
    assert!(matches!(
        kernel.tool_identity("alice", &id),
        Err(KernelError::Backend(_))
    ));
    assert!(matches!(
        kernel.set_tool_identity("alice", &id, "agent:hwrong"),
        Err(KernelError::Backend(_))
    ));

    // The test stands in for the host's identified start; the kernel must carry this exact value.
    kernel
        .set_tool_identity("alice", &id, "agent:h0123456789abcdef0123456789abcd")
        .unwrap();
    assert_eq!(
        kernel.tool_identity("alice", &id).unwrap(),
        "agent:h0123456789abcdef0123456789abcd"
    );
    let second = kernel
        .start("alice", "k2", "p", "{}", "hello")
        .unwrap()
        .value;
    kernel
        .set_tool_identity("alice", &second, "agent:hfedcba9876543210fedcba98765432")
        .unwrap();
    assert_ne!(
        kernel.tool_identity("alice", &id).unwrap(),
        kernel.tool_identity("alice", &second).unwrap()
    );
    assert!(matches!(
        kernel.set_tool_identity("alice", &id, "agent:hfedcba9876543210fedcba98765432"),
        Err(KernelError::Backend(_))
    ));
    kernel.host.generation += 1;
    assert_eq!(
        kernel.tool_identity("alice", &id).unwrap(),
        "agent:h0123456789abcdef0123456789abcd"
    );
}
