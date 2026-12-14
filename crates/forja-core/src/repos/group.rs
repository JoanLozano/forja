//! Agrupacion de repos por propietario (cuenta personal y organizaciones).

use super::RepoSummary;

/// Tipo de propietario de un grupo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerKind {
    /// La propia cuenta.
    Personal,
    /// Una organizacion.
    Organization,
    /// Otro usuario (repos donde solo se colabora).
    Collaborator,
}

/// Repos de un mismo propietario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerGroup {
    /// Usuario u organizacion.
    pub owner: String,
    /// Tipo de propietario.
    pub kind: OwnerKind,
    /// Repos, ordenados por nombre.
    pub repos: Vec<RepoSummary>,
}

/// Agrupa repos por propietario. Primero la cuenta personal, luego las
/// organizaciones y luego los colaboradores, cada bloque por orden alfabetico.
#[must_use]
pub fn group_by_owner(repos: Vec<RepoSummary>, account_login: &str) -> Vec<OwnerGroup> {
    let mut groups: Vec<OwnerGroup> = Vec::new();
    for repo in repos {
        let owner = repo.owner_login().to_owned();
        let idx = groups
            .iter()
            .position(|g| g.owner.eq_ignore_ascii_case(&owner));
        let idx = idx.unwrap_or_else(|| {
            let kind = if owner.eq_ignore_ascii_case(account_login) {
                OwnerKind::Personal
            } else if repo.owner_is_org() {
                OwnerKind::Organization
            } else {
                OwnerKind::Collaborator
            };
            groups.push(OwnerGroup {
                owner,
                kind,
                repos: Vec::new(),
            });
            groups.len() - 1
        });
        groups[idx].repos.push(repo);
    }
    for g in &mut groups {
        g.repos.sort_by_key(|r| r.name.to_ascii_lowercase());
    }
    groups.sort_by_key(|g| (g.kind as u8, g.owner.to_ascii_lowercase()));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repos::model::fixtures::repo;

    #[test]
    fn groups_personal_then_orgs_then_collaborators() {
        let repos = vec![
            repo("zeta-org", "Organization", "b"),
            repo("otro", "User", "c"),
            repo("Grupo-Campestre", "Organization", "web"),
            repo("ana", "User", "zeta"),
            repo("Grupo-Campestre", "Organization", "api"),
            repo("ana", "User", "alfa"),
        ];
        let groups = group_by_owner(repos, "ANA");
        let owners: Vec<_> = groups.iter().map(|g| g.owner.as_str()).collect();
        assert_eq!(owners, ["ana", "Grupo-Campestre", "zeta-org", "otro"]);
        assert_eq!(groups[0].kind, OwnerKind::Personal);
        assert_eq!(groups[1].kind, OwnerKind::Organization);
        assert_eq!(groups[3].kind, OwnerKind::Collaborator);
        let names: Vec<_> = groups[1].repos.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["api", "web"]);
    }

    #[test]
    fn empty_input_gives_no_groups() {
        assert_eq!(group_by_owner(Vec::new(), "ana").len(), 0);
    }
}
