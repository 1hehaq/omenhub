//! Who may change how the laptop runs: root, whoever sits at it, and the members of a few groups.

use std::fs;

use omen_hw::Root;

use crate::sys::Peer;

/// The first one is for whom the administrators choose. The others are the administrators, as the
/// distributions call them.
const GROUPS: [&str; 3] = ["omenhub", "wheel", "sudo"];

/// Where logind, with systemd or without it, writes down who has the laptop's screen and keyboard.
const SEAT: &str = "/run/systemd/seats/seat0";

/// Whether whoever is at the other end may use the service. `root` is where the system's files are.
pub fn may_use(peer: &Peer, root: &Root) -> bool {
    let read = |path| fs::read_to_string(root.path(path)).unwrap_or_default();
    peer.user == 0
        || sits_here(&read(SEAT)) == Some(peer.user)
        || trusted(&read("/etc/group")).any(|group| peer.groups.contains(&group))
}

fn sits_here(seat: &str) -> Option<u32> {
    seat.lines().find_map(|line| line.strip_prefix("ACTIVE_UID="))?.parse().ok()
}

/// The numbers of the groups above in the text of `/etc/group`.
fn trusted(groups: &str) -> impl Iterator<Item = u32> {
    groups.lines().filter_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        GROUPS.contains(&name).then(|| fields.nth(1)?.parse().ok())?
    })
}

#[cfg(test)]
mod tests {
    use omen_hw::fixture::Fixture;

    use super::*;

    fn may(f: &Fixture, user: u32, groups: &[u32]) -> bool {
        may_use(&Peer { user, groups: groups.to_vec() }, &f.root())
    }

    #[test]
    fn root_needs_nothing_and_a_stranger_gets_nothing() {
        let f = Fixture::new();
        assert!(may(&f, 0, &[0]));
        assert!(!may(&f, 1000, &[1000, 100]), "where nothing says who sits here, nobody does");
    }

    #[test]
    fn whoever_sits_at_the_laptop_may() {
        let f = Fixture::new();
        let seat = "/run/systemd/seats/seat0";
        f.set(seat, "# This is private data. Do not parse.\nIS_SEAT0=1\nACTIVE=3\nACTIVE_UID=1000\nSESSIONS=3 5\nUIDS=1000 1001\n");
        assert!(may(&f, 1000, &[1000]));
        assert!(!may(&f, 1001, &[1001]), "logged in, but somebody else has the screen");
        assert!(!may(&f, 100, &[100]) && !may(&f, 10000, &[10000]), "a part of the number is another number");
        f.set(seat, "IS_SEAT0=1\nACTIVE=5\nACTIVE_UID=1001\nUIDS=1000 1001\n");
        assert!(may(&f, 1001, &[1001]) && !may(&f, 1000, &[1000]));
        f.set(seat, "IS_SEAT0=1\nUIDS=\n");
        assert!(!may(&f, 1000, &[1000]), "nobody is there");
    }

    #[test]
    fn administrators_may_from_anywhere_and_those_they_choose() {
        let f = Fixture::new();
        f.set("/etc/group", "root:x:0:\nsudo:x:27:\nwheel:x:998:someone\nomenhub:x:970:friend\nwheelers:x:5:\nusers:x:100:\n");
        for (group, name) in [(27, "sudo"), (998, "wheel"), (970, "omenhub")] {
            assert!(may(&f, 1000, &[1000, 100, group]), "{name}");
        }
        assert!(!may(&f, 1000, &[1000, 100, 5]));
        assert!(!may(&f, 1000, &[1000, 0]), "the group of root is not root");
        f.set("/etc/group", "root:x:0:\nwheel:x::\nsudo\nusers:x:100:\n");
        assert!(!may(&f, 1000, &[1000, 100, 998, 27]), "a group without a number has no members");
    }
}
