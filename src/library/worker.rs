//! Background worker for slow library operations: folder scanning, metadata
//! probing, availability checks and native file dialogs. Results come back
//! through a channel the UI drains every frame, so the UI never blocks.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use crate::decode;
use crate::model::{AudioMeta, CategoryId, SoundId};

use super::import::{self, collect_audio_files};

pub enum Job {
    /// Expand + probe user-provided files/folders.
    Import {
        inputs: Vec<PathBuf>,
        category: Option<CategoryId>,
    },
    /// Probe a replacement file for a missing sound.
    Relocate { sound: SoundId, path: PathBuf },
    /// Check which stored paths still exist; probe entries lacking metadata.
    Validate {
        entries: Vec<(SoundId, PathBuf, bool)>,
    },
}

pub enum WorkResult {
    ImportStarted {
        count: usize,
    },
    Imported {
        ok: Vec<(PathBuf, AudioMeta)>,
        failed: Vec<(PathBuf, String)>,
        unsupported: Vec<PathBuf>,
        category: Option<CategoryId>,
    },
    Relocated {
        sound: SoundId,
        path: PathBuf,
        result: Result<AudioMeta, String>,
    },
    Validated {
        availability: Vec<(SoundId, bool)>,
        metas: Vec<(SoundId, AudioMeta)>,
    },
    /// Files chosen in a native dialog.
    Picked {
        purpose: PickPurpose,
        paths: Vec<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickPurpose {
    Import { category: Option<CategoryId> },
    Relocate(SoundId),
}

pub type Notify = Arc<dyn Fn() + Send + Sync>;

pub struct Worker {
    jobs: Sender<Job>,
    results_tx: Sender<WorkResult>,
    results: Receiver<WorkResult>,
    notify: Notify,
}

impl Worker {
    pub fn spawn(notify: Notify) -> Self {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (results_tx, results) = mpsc::channel();
        let tx = results_tx.clone();
        let n = notify.clone();
        std::thread::Builder::new()
            .name("rustpad-library".into())
            .spawn(move || {
                for job in job_rx {
                    let result = run(job, &tx, &n);
                    if tx.send(result).is_err() {
                        break;
                    }
                    n();
                }
            })
            .expect("spawn library worker");
        Self {
            jobs,
            results_tx,
            results,
            notify,
        }
    }

    pub fn submit(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    pub fn try_recv(&self) -> Option<WorkResult> {
        self.results.try_recv().ok()
    }

    /// Opens a native file dialog without blocking the UI thread.
    pub fn pick(&self, purpose: PickPurpose, folder: bool) {
        let tx = self.results_tx.clone();
        let notify = self.notify.clone();
        let task = move || {
            let paths = pick_blocking(purpose, folder);
            if !paths.is_empty() {
                let _ = tx.send(WorkResult::Picked { purpose, paths });
                notify();
            }
        };
        // macOS requires dialogs on the main thread; elsewhere a helper
        // thread keeps the window responsive while the dialog is open.
        if cfg!(target_os = "macos") {
            task();
        } else {
            std::thread::spawn(task);
        }
    }
}

fn audio_filter(dialog: rfd::FileDialog) -> rfd::FileDialog {
    dialog
        .add_filter("Áudio", &import::SUPPORTED_EXTENSIONS)
        .add_filter("Todos os arquivos", &["*"])
}

fn pick_blocking(purpose: PickPurpose, folder: bool) -> Vec<PathBuf> {
    match purpose {
        PickPurpose::Import { .. } if folder => rfd::FileDialog::new()
            .set_title("Importar pasta de sons")
            .pick_folder()
            .into_iter()
            .collect(),
        PickPurpose::Import { .. } => audio_filter(rfd::FileDialog::new())
            .set_title("Importar sons")
            .pick_files()
            .unwrap_or_default(),
        PickPurpose::Relocate(_) => audio_filter(rfd::FileDialog::new())
            .set_title("Localizar arquivo de áudio")
            .pick_file()
            .into_iter()
            .collect(),
    }
}

fn run(job: Job, tx: &Sender<WorkResult>, notify: &Notify) -> WorkResult {
    match job {
        Job::Import { inputs, category } => {
            let collected = collect_audio_files(&inputs);
            let _ = tx.send(WorkResult::ImportStarted {
                count: collected.files.len(),
            });
            notify();
            let mut ok = Vec::new();
            let mut failed = Vec::new();
            for path in collected.files {
                match decode::probe(&path) {
                    Ok(meta) => ok.push((path, meta)),
                    Err(e) => failed.push((path, e.to_string())),
                }
            }
            WorkResult::Imported {
                ok,
                failed,
                unsupported: collected.unsupported,
                category,
            }
        }
        Job::Relocate { sound, path } => {
            let result = decode::probe(&path).map_err(|e| e.to_string());
            WorkResult::Relocated {
                sound,
                path,
                result,
            }
        }
        Job::Validate { entries } => {
            let mut availability = Vec::with_capacity(entries.len());
            let mut metas = Vec::new();
            for (id, path, needs_meta) in entries {
                let available = import::is_available(&path);
                availability.push((id, available));
                if available
                    && needs_meta
                    && let Ok(meta) = decode::probe(&path)
                {
                    metas.push((id, meta));
                }
            }
            WorkResult::Validated {
                availability,
                metas,
            }
        }
    }
}
