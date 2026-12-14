//! Comando `forja repos`.

use crate::account::open_accounts;
use crate::util::AnyResult;
use forja_core::repos::{OwnerGroup, OwnerKind, RepoLister, RepoSummary, group_by_owner};

pub(crate) fn print_repo(r: &RepoSummary) {
    let mut tags = Vec::new();
    if r.private {
        tags.push("privado");
    }
    if r.fork {
        tags.push("fork");
    }
    if r.archived {
        tags.push("archivado");
    }
    let tags = if tags.is_empty() {
        String::new()
    } else {
        format!(" [{}]", tags.join(", "))
    };
    let desc = r.description.as_deref().unwrap_or("");
    println!("    {}{tags} {desc}", r.name);
}

fn group_json(g: &OwnerGroup) -> serde_json::Value {
    let kind = match g.kind {
        OwnerKind::Personal => "personal",
        OwnerKind::Organization => "organization",
        OwnerKind::Collaborator => "collaborator",
    };
    let repos: Vec<_> = g
        .repos
        .iter()
        .map(|r| {
            serde_json::json!({
                "full_name": r.full_name,
                "name": r.name,
                "private": r.private,
                "fork": r.fork,
                "archived": r.archived,
                "default_branch": r.default_branch,
                "clone_url": r.clone_url,
                "description": r.description,
                "pushed_at": r.pushed_at,
            })
        })
        .collect();
    serde_json::json!({ "owner": g.owner, "kind": kind, "repos": repos })
}

pub(crate) fn print_group(g: &OwnerGroup) {
    let kind = match g.kind {
        OwnerKind::Personal => "personal",
        OwnerKind::Organization => "organizacion",
        OwnerKind::Collaborator => "colaboracion",
    };
    println!("  {} ({kind}, {} repos)", g.owner, g.repos.len());
    for r in &g.repos {
        print_repo(r);
    }
}

pub(crate) async fn repos(
    account: Option<String>,
    org: Option<String>,
    all: bool,
    json: bool,
) -> AnyResult<()> {
    let accounts = open_accounts()?;
    let logins: Vec<String> = if all {
        accounts.list().iter().map(|a| a.login.clone()).collect()
    } else if let Some(login) = account {
        vec![login]
    } else {
        let active = accounts
            .active()
            .ok_or("no hay cuentas; usa `forja account add --profile work|personal`")?;
        vec![active.login.clone()]
    };
    if logins.is_empty() {
        return Err("no hay cuentas registradas".into());
    }

    let mut failed = false;
    let mut json_out = Vec::new();
    for login in &logins {
        if !json {
            println!("{login}");
        }
        let result = async {
            let lister = RepoLister::new(&accounts.token(login)?)?;
            Ok::<_, Box<dyn std::error::Error>>(lister.list().await?)
        }
        .await;
        match result {
            Ok(list) => {
                let groups = group_by_owner(list, login);
                let selected: Vec<_> = groups
                    .iter()
                    .filter(|g| {
                        org.as_deref()
                            .is_none_or(|o| g.owner.eq_ignore_ascii_case(o))
                    })
                    .collect();
                if json {
                    json_out.push(serde_json::json!({
                        "account": login,
                        "groups": selected.iter().map(|g| group_json(g)).collect::<Vec<_>>(),
                    }));
                } else {
                    for g in &selected {
                        print_group(g);
                    }
                    if selected.is_empty() {
                        println!("  (sin repos para mostrar)");
                    }
                }
            }
            Err(e) => {
                eprintln!("  error ({login}): {e}");
                failed = true;
            }
        }
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&json_out)?);
    } else {
        println!(
            "Si falta una organizacion, puede que restrinja OAuth Apps de terceros: pide a un admin que apruebe Forja."
        );
    }
    if failed {
        return Err("no se pudieron listar los repos de alguna cuenta".into());
    }
    Ok(())
}
