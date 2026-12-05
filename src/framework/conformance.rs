//! The same tests for every database: each driver must pass them all. SQLite runs them always;
//! PostgreSQL runs them when `KNOWLEDGE_NEST_TEST_DATABASE_URL` names a database to use, each run
//! in a schema of its own.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use super::db::{
    Change, ColumnType, Database, DbErrorKind, DbValue, Migration, PostgresDriver, SqliteDriver,
    TableDef,
};
use super::engine::{Engine, Input, ModuleRegistry, Plan, PlannedStep, RunOptions};
use super::module::{StepContext, StepError, StepModule, StepOutput, TYPE_MISMATCH};
use super::runlog::{
    Actor, Entry, ModuleUse, NameSpace, NewRun, NewStep, Outcome, ProcessId, Progress, RunEnd,
    StepEnd, StepKey,
};
use super::snapshots::{Snapshot, read_list, write_list};
use super::storage::{ObjectsConfig, Storage};
use super::types::{Arg, ItemShape, ParamDef, ParamKind, Type, TypeDef, TypeRegistry};
use super::{Millis, ObjectId, StoreErrorKind};

fn sqlite() -> (tempfile::TempDir, Storage) {
    let folder = tempfile::tempdir().unwrap();
    let db = Database::new(Box::new(
        SqliteDriver::open(&folder.path().join("nest.sqlite")).unwrap(),
    ));
    (
        folder,
        Storage::on(Arc::new(db), ObjectsConfig::Database).unwrap(),
    )
}

/// A fresh schema on the test PostgreSQL, or `None` when none is configured.
fn postgres() -> Option<Storage> {
    let url = std::env::var("KNOWLEDGE_NEST_TEST_DATABASE_URL").ok()?;
    let schema = format!("nest_test_{}", uuid::Uuid::new_v4().simple());
    let db = Database::new(Box::new(PostgresDriver::open(&url, Some(&schema)).unwrap()));
    Some(Storage::on(Arc::new(db), ObjectsConfig::Database).unwrap())
}

fn every_database(test: impl Fn(&Storage)) {
    let (_folder, storage) = sqlite();
    test(&storage);
    if let Some(storage) = postgres() {
        test(&storage);
    }
}

#[test]
fn objects_on_every_database() {
    every_database(objects);
}

#[test]
fn database_on_every_database() {
    every_database(database);
}

#[test]
fn snapshots_on_every_database() {
    every_database(snapshots);
}

#[test]
fn run_log_on_every_database() {
    every_database(run_log);
}

#[test]
fn engine_on_every_database() {
    every_database(engine);
}

#[test]
fn notices_on_every_database() {
    every_database(notices);
}

fn objects(storage: &Storage) {
    let objects = storage.objects.as_ref();
    let first = objects.put(b"hello").unwrap();
    assert_eq!(objects.put(b"hello").unwrap(), first);
    let empty = objects.put(b"").unwrap();
    assert_ne!(empty, first);
    assert_eq!(objects.find(b"hello").unwrap(), Some(first.clone()));
    assert_eq!(objects.find(b"other").unwrap(), None);
    assert_eq!(objects.get(&first).unwrap().as_deref(), Some(&b"hello"[..]));
    assert_eq!(objects.get(&empty).unwrap().as_deref(), Some(&b""[..]));
    assert_eq!(objects.size(&first).unwrap(), Some(5));
    assert_eq!(objects.get(&ObjectId("not-an-id".into())).unwrap(), None);
    objects
        .remove(&[first.clone(), ObjectId("not-an-id".into())])
        .unwrap();
    assert_eq!(objects.get(&first).unwrap(), None);
    assert_eq!(objects.size(&first).unwrap(), None);
    assert_ne!(
        objects.put(b"hello").unwrap(),
        first,
        "a removed ID is not given again"
    );
}

fn database(storage: &Storage) {
    let db = storage.db.as_ref();
    let table = TableDef::new("trial")
        .column("id", ColumnType::Serial)
        .column("word", ColumnType::Text)
        .nullable("data", ColumnType::Json);
    let migrations = [Migration {
        version: 1,
        changes: vec![Change::CreateTable(table.unique(&["word"]))],
    }];
    db.migrate("trial", &migrations).unwrap();
    db.migrate("trial", &migrations).unwrap();
    let too_new = db.migrate("trial", &[]).unwrap_err();
    assert_eq!(too_new.kind, DbErrorKind::TooNew);

    db.execute(
        "INSERT INTO trial (word, data) VALUES ($1, $2)",
        &["a".into(), DbValue::Json(json!({ "n": 1 }))],
    )
    .unwrap();
    let conflict = db
        .execute("INSERT INTO trial (word) VALUES ($1)", &["a".into()])
        .unwrap_err();
    assert_eq!(conflict.kind, DbErrorKind::Conflict);
    let row = db
        .row(
            "SELECT word, data FROM trial WHERE word = $1",
            &["a".into()],
        )
        .unwrap()
        .unwrap();
    assert_eq!(row.text(0).unwrap(), "a");
    assert_eq!(row.json(1).unwrap(), json!({ "n": 1 }));

    let rows: Vec<Vec<DbValue>> = ["a", "b", "c"]
        .iter()
        .map(|&word| vec![word.into()])
        .collect();
    assert_eq!(
        db.insert_many("trial", &["word"], &rows, super::db::OnConflict::Ignore)
            .unwrap(),
        2
    );

    // A transaction dropped without commit leaves nothing; a committed one stays.
    let failed: Result<(), _> = db.transaction(|transaction| {
        transaction.execute("INSERT INTO trial (word) VALUES ($1)", &["d".into()])?;
        Err(super::db::DbError::other("stop"))
    });
    assert!(failed.is_err());
    db.transaction(|transaction| {
        transaction.execute("INSERT INTO trial (word) VALUES ($1)", &["e".into()])?;
        Ok(())
    })
    .unwrap();
    let words: Vec<String> = db
        .rows("SELECT word FROM trial ORDER BY word", &[])
        .unwrap()
        .iter()
        .map(|row| row.text(0).unwrap())
        .collect();
    assert_eq!(words, ["a", "b", "c", "e"]);
    assert!(!db.has_extension("surely_not_installed").unwrap());
}

fn notices(storage: &Storage) {
    let db = storage.db.as_ref();
    let mut listener = db.listen(&["releases"]).unwrap();
    db.notify("others", "x").unwrap();
    db.notify("releases", "docs").unwrap();
    let notice = listener.next(Duration::from_secs(5)).unwrap().unwrap();
    assert_eq!(
        (notice.channel.as_str(), notice.payload.as_str()),
        ("releases", "docs")
    );
    assert_eq!(listener.next(Duration::from_millis(200)).unwrap(), None);
}

fn words(lang: &str) -> Type {
    Type::new("Words", 1, vec![Arg::Symbol(lang.into())])
}

fn snapshots(storage: &Storage) {
    let (objects, snapshots) = (storage.objects.as_ref(), storage.snapshots.as_ref());
    let items = vec!["1".to_owned(), "2".to_owned()];
    let list = write_list(objects, &items).unwrap();
    assert_eq!(read_list(objects, &list).unwrap(), items);

    let (first, new) = snapshots.create(&words("en"), &list, 2).unwrap();
    assert!(new);
    assert_eq!(first.ty, words("en"));
    assert_eq!(first.count, 2);
    let (again, new) = snapshots.create(&words("en"), &list, 2).unwrap();
    assert!(!new);
    assert_eq!(again, first);
    let (other, new) = snapshots.create(&words("ja"), &list, 2).unwrap();
    assert!(new);
    assert_ne!(other.id, first.id);

    assert_eq!(snapshots.get(first.id).unwrap(), Some(first.clone()));
    assert_eq!(
        snapshots.find(&words("ja"), &list).unwrap(),
        Some(other.clone())
    );
    assert_eq!(snapshots.find(&words("fr"), &list).unwrap(), None);
    let newest: Vec<_> = snapshots
        .of_type("Words", 10)
        .unwrap()
        .into_iter()
        .map(|snapshot| snapshot.id)
        .collect();
    assert_eq!(newest, [other.id, first.id]);

    let open = Type::new("Words", 1, vec![Arg::Open]);
    assert_eq!(
        snapshots.create(&open, &list, 2).unwrap_err().kind,
        StoreErrorKind::Invalid
    );
}

fn run_log(storage: &Storage) {
    let (objects, snapshots, runs) = (
        storage.objects.as_ref(),
        storage.snapshots.as_ref(),
        storage.runs.as_ref(),
    );
    let actor = Actor {
        host: "host-a".into(),
        user: "someone".into(),
    };
    let run = runs
        .start_run(NewRun {
            command: "build".into(),
            config: None,
            plan: None,
            cause: None,
            actor: actor.clone(),
        })
        .unwrap();
    assert_eq!(run.actor, actor);
    assert!(run.ended.is_none());
    assert_eq!(runs.live_runs(Millis(60_000)).unwrap().len(), 1);

    let list = write_list(objects, &["7".to_owned()]).unwrap();
    let (input, _) = snapshots.create(&words("en"), &list, 1).unwrap();
    let module = ModuleUse {
        name: "upper".into(),
        version: "1".into(),
        args: json!({ "x": 1 }),
    };
    let process = ProcessId::of(&module);
    let key = StepKey::of(&process, &[input.id]);
    assert_ne!(key, StepKey::of(&process, &[]));
    let step = runs
        .start_step(NewStep {
            run: run.id,
            position: 0,
            stage: "transform".into(),
            module: module.clone(),
            process: process.clone(),
            inputs: vec![input.id],
            output_type: Type::new("Words", 1, vec![Arg::Open]),
            source: Some("docs".into()),
            key: Some(key.clone()),
        })
        .unwrap();
    assert_eq!(runs.step(step.id).unwrap().unwrap(), step);
    assert_eq!(runs.reusable(&key).unwrap(), None);

    runs.heartbeat(
        run.id,
        Some(Progress {
            step: step.id,
            done: 3,
            total: Some(9),
        }),
    )
    .unwrap();
    assert_eq!(
        runs.run(run.id).unwrap().unwrap().progress,
        Some(Progress {
            step: step.id,
            done: 3,
            total: Some(9)
        })
    );

    let (a, b) = (ObjectId("a".into()), ObjectId("b".into()));
    let entries = [
        Entry::Produced {
            step: step.id,
            input: a.clone(),
            output: b.clone(),
        },
        Entry::Produced {
            step: step.id,
            input: a.clone(),
            output: b.clone(),
        },
        Entry::Observed {
            step: step.id,
            name: "x.md".into(),
            size: 10,
            modified: Millis(5),
            object: Some(a.clone()),
        },
        Entry::Failed {
            step: step.id,
            name: "y.md".into(),
            code: "UNREADABLE".into(),
            message: "bad".into(),
        },
        Entry::Purged {
            run: run.id,
            object: a.clone(),
        },
    ];
    runs.record(&entries).unwrap();
    runs.record(&entries[..1]).unwrap();
    assert_eq!(runs.produced(&process, &a).unwrap(), vec![b.clone()]);
    assert!(runs.produced(&process, &b).unwrap().is_empty());
    // One input that makes several outputs keeps them in the order they were recorded.
    let (c, z, y) = (
        ObjectId("c".into()),
        ObjectId("z".into()),
        ObjectId("y".into()),
    );
    runs.record(&[
        Entry::Produced {
            step: step.id,
            input: c.clone(),
            output: z.clone(),
        },
        Entry::Produced {
            step: step.id,
            input: c.clone(),
            output: y.clone(),
        },
    ])
    .unwrap();
    assert_eq!(runs.produced(&process, &c).unwrap(), vec![z, y]);
    let seen = runs.last_observed("docs", "x.md").unwrap().unwrap();
    assert_eq!(
        (seen.size, seen.modified, seen.object),
        (10, Millis(5), Some(a.clone()))
    );
    assert_eq!(runs.last_observed("other", "x.md").unwrap(), None);
    assert_eq!(runs.failures(step.id).unwrap().len(), 1);

    let (output, _) = snapshots.create(&words("EN"), &list, 1).unwrap();
    runs.end_step(
        step.id,
        StepEnd {
            outcome: Outcome::Created,
            output: Some(output.id),
            degraded: true,
            counts: json!({ "items": 1 }),
            stats: Value::Null,
            at: Millis::now(),
        },
    )
    .unwrap();
    let reusable = runs.reusable(&key).unwrap().unwrap();
    assert_eq!(reusable.id, step.id);
    let ended = reusable.ended.unwrap();
    assert_eq!(
        (ended.outcome, ended.output, ended.degraded),
        (Outcome::Created, Some(output.id), true)
    );
    assert_eq!(ended.counts, json!({ "items": 1 }));
    assert_eq!(runs.producer(output.id).unwrap().unwrap().id, step.id);
    assert_eq!(
        runs.consumers(input.id)
            .unwrap()
            .iter()
            .map(|step| step.id)
            .collect::<Vec<_>>(),
        [step.id]
    );
    assert_eq!(runs.steps(run.id).unwrap().len(), 1);

    runs.end_run(run.id, RunEnd::Succeeded).unwrap();
    assert_eq!(
        runs.run(run.id).unwrap().unwrap().ended.map(|(end, _)| end),
        Some(RunEnd::Succeeded)
    );
    assert!(runs.live_runs(Millis(60_000)).unwrap().is_empty());
    assert_eq!(runs.runs(10).unwrap()[0].id, run.id);

    let space = NameSpace::Tag {
        type_name: "Words".into(),
    };
    let named = runs
        .move_name(&space, "latest", None, Some(input.id), run.id)
        .unwrap();
    assert_eq!(named.seq, 1);
    let stale = runs
        .move_name(&space, "latest", None, Some(output.id), run.id)
        .unwrap_err();
    assert_eq!(stale.kind, StoreErrorKind::Conflict);
    runs.move_name(&space, "latest", Some(1), Some(output.id), run.id)
        .unwrap();
    runs.move_name(&space, "gone", None, Some(output.id), run.id)
        .unwrap();
    runs.move_name(&space, "gone", Some(1), None, run.id)
        .unwrap();
    assert_eq!(
        runs.name(&space, "latest").unwrap().unwrap().snapshot,
        Some(output.id)
    );
    assert_eq!(runs.name(&space, "gone").unwrap().unwrap().snapshot, None);
    let current: Vec<String> = runs
        .names(&space)
        .unwrap()
        .into_iter()
        .map(|named| named.name)
        .collect();
    assert_eq!(current, ["latest"]);
    assert_eq!(runs.name_history(&space, "latest").unwrap().len(), 2);
    assert!(runs.names(&NameSpace::Release).unwrap().is_empty());
}

// The engine, with three small modules: `scan` reads its items from its arguments as if from a
// folder, `upper` turns each item to upper case, and `count` makes a snapshot whose type has an
// argument only running decides.

struct Scan;

impl StepModule for Scan {
    fn name(&self) -> &str {
        "scan"
    }

    fn version(&self) -> &str {
        "1"
    }

    fn external(&self) -> bool {
        true
    }

    fn output_type(&self, inputs: &[&Type], _args: &Value) -> Result<Type, StepError> {
        if !inputs.is_empty() {
            return Err(StepError::new(TYPE_MISMATCH, "scan takes no inputs"));
        }
        Ok(Type::new("Files", 1, vec![]))
    }

    fn run(
        &self,
        _inputs: &[Snapshot],
        args: &Value,
        cx: &mut StepContext<'_>,
    ) -> Result<StepOutput, StepError> {
        let mut items = Vec::new();
        for (index, text) in args["items"].as_array().into_iter().flatten().enumerate() {
            let text = text.as_str().unwrap_or_default();
            let name = format!("file-{index}");
            let id = cx.objects().put(text.as_bytes())?;
            cx.observed(&name, text.len() as u64, Millis(1), Some(id.clone()))?;
            items.push(id.0);
        }
        Ok(StepOutput::new(Type::new("Files", 1, vec![]), items))
    }
}

/// Fails after this many new items when set; counts the items it really turned.
struct Upper {
    calls: AtomicUsize,
    fail_after: AtomicUsize,
}

impl StepModule for Upper {
    fn name(&self) -> &str {
        "upper"
    }

    fn version(&self) -> &str {
        "1"
    }

    fn output_type(&self, inputs: &[&Type], args: &Value) -> Result<Type, StepError> {
        match inputs {
            [files] if files.name == "Files" => Ok(words(args["lang"].as_str().unwrap_or("en"))),
            [other] => Err(StepError::mismatch("upper's input", "Files", other)),
            _ => Err(StepError::new(TYPE_MISMATCH, "upper takes one input")),
        }
    }

    fn run(
        &self,
        inputs: &[Snapshot],
        args: &Value,
        cx: &mut StepContext<'_>,
    ) -> Result<StepOutput, StepError> {
        let items = cx.items(&inputs[0])?;
        let mut out = Vec::new();
        let mut fresh = 0;
        for (done, item) in items.iter().enumerate() {
            let input = ObjectId(item.clone());
            let output = match cx.reuse(&input)? {
                Some(outputs) => outputs[0].clone(),
                None => {
                    if fresh == self.fail_after.load(Ordering::SeqCst) {
                        return Err(StepError::new("BROKEN", "upper broke"));
                    }
                    fresh += 1;
                    self.calls.fetch_add(1, Ordering::SeqCst);
                    let text = String::from_utf8(cx.objects().get(&input)?.unwrap()).unwrap();
                    let output = cx.objects().put(text.to_uppercase().as_bytes())?;
                    cx.produced(input, output.clone())?;
                    output
                }
            };
            out.push(output.0);
            cx.progress(done as u64 + 1, Some(items.len() as u64));
        }
        Ok(StepOutput::new(
            self.output_type(&[&inputs[0].ty], args)?,
            out,
        ))
    }
}

struct Count;

impl StepModule for Count {
    fn name(&self) -> &str {
        "count"
    }

    fn version(&self) -> &str {
        "1"
    }

    fn output_type(&self, inputs: &[&Type], _args: &Value) -> Result<Type, StepError> {
        match inputs {
            [words] if words.name == "Words" => Ok(Type::new(
                "Counted",
                1,
                vec![Arg::Type((*words).clone()), Arg::Open],
            )),
            [other] => Err(StepError::mismatch("count's input", "Words<_>", other)),
            _ => Err(StepError::new(TYPE_MISMATCH, "count takes one input")),
        }
    }

    fn run(
        &self,
        inputs: &[Snapshot],
        _args: &Value,
        cx: &mut StepContext<'_>,
    ) -> Result<StepOutput, StepError> {
        let n = cx.items(&inputs[0])?.len() as i64;
        let id = cx.objects().put(n.to_string().as_bytes())?;
        let ty = Type::new(
            "Counted",
            1,
            vec![Arg::Type(inputs[0].ty.clone()), Arg::Int(n)],
        );
        Ok(StepOutput::new(ty, vec![id.0]))
    }
}

fn types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    let def = |name: &str, params: Vec<ParamDef>| TypeDef {
        name: name.into(),
        version: 1,
        reads: vec![],
        params,
        items: ItemShape::Objects,
        description: String::new(),
    };
    types.register(def("Files", vec![]));
    types.register(def("Words", vec![ParamDef::new("lang", ParamKind::Symbol)]));
    types.register(def(
        "Counted",
        vec![
            ParamDef::new("of", ParamKind::Type),
            ParamDef::new("n", ParamKind::Int),
        ],
    ));
    types
}

fn plan(items: &[&str]) -> Plan {
    let step = |stage: &str, module: &str, args: Value, inputs: Vec<Input>, tag: Option<&str>| {
        PlannedStep {
            stage: stage.into(),
            module: module.into(),
            args,
            inputs,
            source: (module == "scan").then(|| "docs".to_owned()),
            tag: tag.map(str::to_owned),
        }
    };
    Plan {
        steps: vec![
            step("source", "scan", json!({ "items": items }), vec![], None),
            step(
                "transform",
                "upper",
                json!({ "lang": "en" }),
                vec![Input::Step(0)],
                None,
            ),
            step(
                "index",
                "count",
                json!({}),
                vec![Input::Step(1)],
                Some("latest"),
            ),
        ],
    }
}

fn engine(storage: &Storage) {
    let upper = Arc::new(Upper {
        calls: AtomicUsize::new(0),
        fail_after: AtomicUsize::new(usize::MAX),
    });
    let mut modules = ModuleRegistry::new();
    modules.register(Arc::new(Scan));
    modules.register(upper.clone());
    modules.register(Arc::new(Count));
    let mut engine = Engine::new(storage, modules, types());
    engine.heartbeat_every = Duration::from_millis(20);

    // Types flow through the plan before anything runs.
    let planned = engine.validate(&plan(&["a", "b"])).unwrap();
    assert_eq!(planned[2].to_string(), "Counted<Words<en>, ?>");
    let mut wrong = plan(&["a"]);
    wrong.steps[2].inputs = vec![Input::Step(0)];
    let error = engine.validate(&wrong).unwrap_err();
    assert_eq!(
        (error.code.as_str(), error.position),
        (TYPE_MISMATCH, Some(2))
    );
    let runs_before = storage.runs.runs(100).unwrap().len();
    assert!(engine.run(&wrong, RunOptions::new("build")).is_err());
    assert_eq!(
        storage.runs.runs(100).unwrap().len(),
        runs_before,
        "a plan that does not fit starts no run"
    );

    // The first run makes everything and moves the tag.
    let first = engine
        .run(&plan(&["a", "b", "c"]), RunOptions::new("build"))
        .unwrap();
    let outcomes: Vec<Outcome> = first.steps.iter().map(|step| step.outcome).collect();
    assert_eq!(
        outcomes,
        [Outcome::Created, Outcome::Created, Outcome::Created]
    );
    assert_eq!(upper.calls.load(Ordering::SeqCst), 3);
    let counted = &first.steps[2].output;
    assert_eq!(counted.ty.to_string(), "Counted<Words<en>, 3>");
    let items = read_list(storage.objects.as_ref(), &first.steps[1].output.list).unwrap();
    let texts: Vec<String> = items
        .iter()
        .map(|id| {
            String::from_utf8(storage.objects.get(&ObjectId(id.clone())).unwrap().unwrap()).unwrap()
        })
        .collect();
    assert_eq!(texts, ["A", "B", "C"]);
    assert_eq!(first.names.len(), 1);
    let space = NameSpace::Tag {
        type_name: "Counted".into(),
    };
    assert_eq!(
        storage
            .runs
            .name(&space, "latest")
            .unwrap()
            .unwrap()
            .snapshot,
        Some(counted.id)
    );
    let run = storage.runs.run(first.run).unwrap().unwrap();
    assert_eq!(run.ended.map(|(end, _)| end), Some(RunEnd::Succeeded));
    let plan_object = storage
        .objects
        .get(run.plan.as_ref().unwrap())
        .unwrap()
        .unwrap();
    let kept: Value = serde_json::from_slice(&plan_object).unwrap();
    assert_eq!(kept["steps"][2]["output_type"], "Counted@1<Words@1<en>,?>");
    let steps = storage.runs.steps(first.run).unwrap();
    assert_eq!(steps[2].output_type.to_string(), "Counted<Words<en>, ?>");
    assert_eq!(steps[0].key, None, "a step that reads outside has no key");
    assert_eq!(
        storage.runs.producer(counted.id).unwrap().unwrap().id,
        steps[2].id
    );

    // The same again: the scan runs and finds the same snapshot; the rest is taken whole.
    let second = engine
        .run(&plan(&["a", "b", "c"]), RunOptions::new("build"))
        .unwrap();
    let outcomes: Vec<Outcome> = second.steps.iter().map(|step| step.outcome).collect();
    assert_eq!(
        outcomes,
        [Outcome::Unchanged, Outcome::Reused, Outcome::Reused]
    );
    assert_eq!(upper.calls.load(Ordering::SeqCst), 3);
    assert_eq!(second.steps[2].output.id, counted.id);

    // A new item: only it is turned. Then a failure part way, and a run that goes on from it.
    let third = engine
        .run(&plan(&["a", "b", "c", "d"]), RunOptions::new("build"))
        .unwrap();
    assert_eq!(third.steps[1].outcome, Outcome::Created);
    assert_eq!(upper.calls.load(Ordering::SeqCst), 4);

    upper.fail_after.store(1, Ordering::SeqCst);
    let failed = engine
        .run(&plan(&["a", "e", "f", "g"]), RunOptions::new("build"))
        .unwrap_err();
    assert_eq!((failed.code.as_str(), failed.position), ("BROKEN", Some(1)));
    assert_eq!(upper.calls.load(Ordering::SeqCst), 5);
    let run = storage.runs.run(failed.run.unwrap()).unwrap().unwrap();
    assert_eq!(run.ended.map(|(end, _)| end), Some(RunEnd::Failed));
    let steps = storage.runs.steps(run.id).unwrap();
    assert_eq!(
        steps[1].ended.as_ref().map(|end| end.outcome),
        Some(Outcome::Failed)
    );
    assert_eq!(steps.len(), 2, "no step starts after the one that failed");

    upper.fail_after.store(usize::MAX, Ordering::SeqCst);
    let resumed = engine
        .run(&plan(&["a", "e", "f", "g"]), RunOptions::new("build"))
        .unwrap();
    assert_eq!(resumed.steps[1].outcome, Outcome::Created);
    assert_eq!(
        upper.calls.load(Ordering::SeqCst),
        7,
        "e was kept by the failed run; f and g are new"
    );
    assert_eq!(
        resumed.steps[2].output.ty.to_string(),
        "Counted<Words<en>, 4>"
    );
    assert_eq!(
        storage.runs.name_history(&space, "latest").unwrap().len(),
        4
    );

    // A live run of the same command keeps an exclusive one from starting.
    let live = storage
        .runs
        .start_run(NewRun {
            command: "build".into(),
            config: None,
            plan: None,
            cause: None,
            actor: Actor::current(),
        })
        .unwrap();
    let mut options = RunOptions::new("build");
    options.exclusive = true;
    let busy = engine.run(&plan(&["a"]), options.clone()).unwrap_err();
    assert_eq!(busy.code, "BUSY");
    storage.runs.end_run(live.id, RunEnd::Cancelled).unwrap();
    engine.run(&plan(&["a"]), options).unwrap();
}
