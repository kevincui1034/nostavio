//! `fit_one_page`: the trimming ladder.

use nv_core::{ResumeBullet, ResumeDoc, ResumeEntry};

use crate::{RenderError, Rendered, Renderer, Result, TemplateRef};

/// One step of the trimming ladder, in the order [`next_cut`] tries them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FitCut {
    /// The last bullet of project `index` (a project keeps at least one here).
    ProjectBullet { index: usize },
    /// Project `index`, whole.
    Project { index: usize },
    /// Every education entry's coursework.
    Coursework,
    /// The last bullet of job `index`.
    JobBullet { index: usize },
}

const JOB_FLOOR: usize = 3;
const JOB_HARD_FLOOR: usize = 2;
const KEEP_PROJECTS: usize = 2;

fn last_with_more_than(entries: &[ResumeEntry], n: usize) -> Option<usize> {
    entries.iter().rposition(|e| e.bullets.len() > n)
}

/// The next thing to drop from `doc`, or `None` when nothing more may go. See
/// [`crate::fit_one_page`] for the order.
pub fn next_cut(doc: &ResumeDoc) -> Option<FitCut> {
    if let Some(index) = last_with_more_than(&doc.projects, 1) {
        return Some(FitCut::ProjectBullet { index });
    }
    if doc.projects.len() > KEEP_PROJECTS {
        return Some(FitCut::Project {
            index: doc.projects.len() - 1,
        });
    }
    if doc.education.iter().any(|e| !e.coursework.is_empty()) {
        return Some(FitCut::Coursework);
    }
    if let Some(index) = last_with_more_than(&doc.experience, JOB_FLOOR) {
        return Some(FitCut::JobBullet { index });
    }
    if !doc.projects.is_empty() {
        return Some(FitCut::Project {
            index: doc.projects.len() - 1,
        });
    }
    if let Some(index) = last_with_more_than(&doc.experience, JOB_HARD_FLOOR) {
        return Some(FitCut::JobBullet { index });
    }
    None
}

fn bullet_label(entry: &ResumeEntry, b: &ResumeBullet, i: usize) -> String {
    if b.id.is_empty() {
        format!("bullet:{}#{}", entry_key(entry), i + 1)
    } else {
        b.id.clone()
    }
}

fn entry_key(e: &ResumeEntry) -> &str {
    if e.note_id.is_empty() {
        &e.heading
    } else {
        &e.note_id
    }
}

/// Apply a cut; returns the labels of what went.
fn apply(doc: &mut ResumeDoc, cut: FitCut) -> Vec<String> {
    match cut {
        FitCut::ProjectBullet { index } | FitCut::JobBullet { index } => {
            let list = if matches!(cut, FitCut::ProjectBullet { .. }) {
                &mut doc.projects
            } else {
                &mut doc.experience
            };
            let Some(entry) = list.get_mut(index) else {
                return Vec::new();
            };
            let i = entry.bullets.len().saturating_sub(1);
            match entry.bullets.pop() {
                Some(b) => vec![bullet_label(entry, &b, i)],
                None => Vec::new(),
            }
        }
        FitCut::Project { index } => {
            if index < doc.projects.len() {
                let p = doc.projects.remove(index);
                vec![format!("project:{}", entry_key(&p))]
            } else {
                Vec::new()
            }
        }
        FitCut::Coursework => {
            for e in &mut doc.education {
                e.coursework.clear();
            }
            vec!["coursework".into()]
        }
    }
}

pub(crate) fn fit_one_page(
    mut doc: ResumeDoc,
    renderer: &dyn Renderer,
    template: &TemplateRef,
) -> Result<(ResumeDoc, Rendered, Vec<String>)> {
    let mut dropped: Vec<String> = Vec::new();
    loop {
        let rendered = renderer.render(&doc, template)?;
        if rendered.pages <= 1 {
            return Ok((doc, rendered, dropped));
        }
        match next_cut(&doc) {
            Some(cut) => dropped.extend(apply(&mut doc, cut)),
            None => {
                return Err(RenderError::DoesNotFit {
                    pages: rendered.pages,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, n: usize) -> ResumeEntry {
        ResumeEntry {
            note_id: id.into(),
            heading: id.into(),
            bullets: (0..n)
                .map(|i| ResumeBullet {
                    id: format!("{id}-{i}"),
                    text: format!("bullet {i}"),
                    note_id: id.into(),
                    bank_id: None,
                })
                .collect(),
            ..ResumeEntry::default()
        }
    }

    /// Run the ladder to exhaustion and list what it drops.
    fn ladder(mut doc: ResumeDoc) -> Vec<String> {
        let mut out = Vec::new();
        while let Some(cut) = next_cut(&doc) {
            out.extend(apply(&mut doc, cut));
        }
        out
    }

    #[test]
    fn ladder_order_protects_jobs() {
        let doc = ResumeDoc {
            education: vec![nv_core::ResumeEducation {
                coursework: vec!["Compilers".into()],
                ..Default::default()
            }],
            experience: vec![entry("job1", 5), entry("job2", 4)],
            projects: vec![entry("p1", 2), entry("p2", 2), entry("p3", 1)],
            ..ResumeDoc::default()
        };
        let got = ladder(doc);
        assert_eq!(
            got,
            vec![
                "p2-1",
                "p1-1",
                "project:p3",
                "coursework",
                "job2-3",
                "job1-4",
                "job1-3",
                "project:p2",
                "project:p1",
                "job2-2",
                "job1-2",
            ]
        );
    }
}
