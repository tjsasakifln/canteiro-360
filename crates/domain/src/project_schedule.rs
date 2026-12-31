//! OP25. Rede de tarefas com dependência fim-início, em dias úteis do
//! calendário declarado. O cálculo não altera contrato nem linha de base.
use crate::{CivilDate, decimal::Percent, measurement_review::valid_text};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use time::{Date, Duration};

const MAX_TASKS: usize = 1_000;
const MAX_DAYS: u32 = 7_300;

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ScheduleError {
    #[error("Escolha ao menos um dia de trabalho por semana e até 400 feriados.")]
    Calendar,
    #[error("Confira o código, o nome, a duração e os recursos da tarefa {0}.")]
    Task(String),
    #[error("O código {0} aparece em mais de uma tarefa.")]
    Duplicate(String),
    #[error("A tarefa {0} depende de {1}, que não existe no cronograma.")]
    Missing(String, String),
    #[error("As dependências formam um ciclo: {0}. Retire uma delas.")]
    Cycle(String),
    #[error(
        "As datas realizadas da tarefa {0} precisam ser coerentes e não podem estar no futuro."
    )]
    Actual(String),
    #[error("O cronograma passa do limite de {MAX_TASKS} tarefas ou de 20 anos.")]
    Size,
}

/// Dias de trabalho e feriados declarados pela equipe. Nada é presumido.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkCalendar {
    /// De segunda a domingo.
    pub working: [bool; 7],
    pub holidays: BTreeSet<CivilDate>,
}

impl WorkCalendar {
    pub fn validate(&self) -> Result<(), ScheduleError> {
        if self.working.iter().any(|w| *w) && self.holidays.len() <= 400 {
            Ok(())
        } else {
            Err(ScheduleError::Calendar)
        }
    }
    pub fn works(&self, day: CivilDate) -> bool {
        let index = usize::from(day.as_naive_date().weekday().number_days_from_monday());
        self.working[index] && !self.holidays.contains(&day)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub task: String,
    /// Dias úteis de espera depois do fim da predecessora.
    pub lag: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub resource: String,
    pub share: Percent,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub code: String,
    pub name: String,
    /// Dias úteis. Zero é marco.
    pub duration: u32,
    pub after: Vec<Dependency>,
    pub not_before: Option<CivilDate>,
    pub resources: Vec<Assignment>,
    pub started_on: Option<CivilDate>,
    pub finished_on: Option<CivilDate>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduleInput {
    pub starts_on: CivilDate,
    /// Data de corte do realizado. O que não começou não fica no passado.
    pub status_on: CivilDate,
    pub calendar: WorkCalendar,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TaskDates {
    pub code: String,
    pub starts_on: CivilDate,
    pub ends_on: CivilDate,
    pub latest_start: CivilDate,
    pub latest_end: CivilDate,
    /// Dias úteis que a tarefa pode atrasar sem mudar o fim do projeto.
    pub total_slack: u32,
    /// Dias úteis que pode atrasar sem mover a tarefa seguinte.
    pub free_slack: u32,
    pub critical: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Overload {
    pub resource: String,
    pub from: CivilDate,
    pub to: CivilDate,
    pub share: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SchedulePlan {
    pub ends_on: CivilDate,
    pub working_days: u32,
    pub tasks: Vec<TaskDates>,
    pub overloads: Vec<Overload>,
}

fn civil(day: Date) -> Result<CivilDate, ScheduleError> {
    CivilDate::from_naive_date(day).map_err(|_| ScheduleError::Size)
}

/// Dias úteis numerados a partir do início do projeto.
struct Axis<'a> {
    calendar: &'a WorkCalendar,
    days: Vec<CivilDate>,
}

impl<'a> Axis<'a> {
    fn new(calendar: &'a WorkCalendar, from: CivilDate) -> Result<Self, ScheduleError> {
        let mut axis = Self {
            calendar,
            days: vec![],
        };
        let mut day = from.as_naive_date();
        while !calendar.works(civil(day)?) {
            day = day.next_day().ok_or(ScheduleError::Size)?;
            if day - from.as_naive_date() > Duration::days(800) {
                return Err(ScheduleError::Calendar);
            }
        }
        axis.days.push(civil(day)?);
        Ok(axis)
    }
    fn grow(&mut self) -> Result<(), ScheduleError> {
        if self.days.len() > MAX_DAYS as usize {
            return Err(ScheduleError::Size);
        }
        let mut day = self.days[self.days.len() - 1].as_naive_date();
        for _ in 0..800 {
            day = day.next_day().ok_or(ScheduleError::Size)?;
            if self.calendar.works(civil(day)?) {
                self.days.push(civil(day)?);
                return Ok(());
            }
        }
        Err(ScheduleError::Calendar)
    }
    fn day(&mut self, index: u32) -> Result<CivilDate, ScheduleError> {
        while self.days.len() <= index as usize {
            self.grow()?;
        }
        Ok(self.days[index as usize])
    }
    /// Primeiro dia útil em ou depois da data.
    fn index(&mut self, day: CivilDate) -> Result<u32, ScheduleError> {
        while self.days[self.days.len() - 1] < day {
            self.grow()?;
        }
        u32::try_from(self.days.partition_point(|d| *d < day)).map_err(|_| ScheduleError::Size)
    }
}

/// Ordem em que as predecessoras vêm antes, ou o ciclo encontrado.
fn order(tasks: &[Task], at: &BTreeMap<&str, usize>) -> Result<Vec<usize>, ScheduleError> {
    let mut state = vec![0_u8; tasks.len()];
    let mut out = Vec::with_capacity(tasks.len());
    for root in 0..tasks.len() {
        if state[root] != 0 {
            continue;
        }
        let mut path = vec![(root, 0_usize)];
        state[root] = 1;
        while let Some((task, next)) = path.last_mut() {
            let current = *task;
            if let Some(dep) = tasks[current].after.get(*next) {
                *next += 1;
                let target = at[dep.task.as_str()];
                match state[target] {
                    0 => {
                        state[target] = 1;
                        path.push((target, 0));
                    }
                    1 => {
                        // O caminho vai da sucessora à predecessora. Mostre no sentido do trabalho.
                        let from = path.iter().position(|p| p.0 == target).unwrap_or(0);
                        let mut names = path[from..]
                            .iter()
                            .rev()
                            .map(|p| tasks[p.0].code.clone())
                            .collect::<Vec<_>>();
                        if let Some(low) = names.iter().min().cloned() {
                            let shift = names.iter().position(|n| *n == low).unwrap_or(0);
                            names.rotate_left(shift);
                            names.push(low);
                        }
                        return Err(ScheduleError::Cycle(names.join(" → ")));
                    }
                    _ => {}
                }
            } else {
                state[current] = 2;
                out.push(current);
                path.pop();
            }
        }
    }
    Ok(out)
}

impl ScheduleInput {
    fn validate(&self) -> Result<BTreeMap<&str, usize>, ScheduleError> {
        self.calendar.validate()?;
        if self.tasks.is_empty() || self.tasks.len() > MAX_TASKS {
            return Err(ScheduleError::Size);
        }
        let mut at = BTreeMap::new();
        for (i, t) in self.tasks.iter().enumerate() {
            let hundred = "100".parse::<Percent>().ok();
            if !valid_text(&t.code, 1, 40)
                || t.code.trim() != t.code
                || !valid_text(&t.name, 2, 200)
                || t.duration > 3_650
                || t.after.len() > 100
                || t.resources.len() > 20
                || t.after.iter().any(|d| d.lag > 3_650)
                || t.resources.iter().any(|r| {
                    !valid_text(&r.resource, 1, 120)
                        || r.share.value().is_zero()
                        || Some(r.share) > hundred
                })
            {
                return Err(ScheduleError::Task(t.code.clone()));
            }
            let late = |d: Option<CivilDate>| d.is_some_and(|d| d > self.status_on);
            if late(t.started_on)
                || late(t.finished_on)
                || (t.finished_on.is_some() && t.started_on.is_none())
                || t.finished_on < t.started_on && t.finished_on.is_some()
                || t.started_on.is_some_and(|d| d < self.starts_on)
            {
                return Err(ScheduleError::Actual(t.code.clone()));
            }
            if at.insert(t.code.as_str(), i).is_some() {
                return Err(ScheduleError::Duplicate(t.code.clone()));
            }
        }
        for t in &self.tasks {
            if let Some(d) = t.after.iter().find(|d| !at.contains_key(d.task.as_str())) {
                return Err(ScheduleError::Missing(t.code.clone(), d.task.clone()));
            }
        }
        Ok(at)
    }

    pub fn plan(&self) -> Result<SchedulePlan, ScheduleError> {
        let at = self.validate()?;
        let order = order(&self.tasks, &at)?;
        let mut axis = Axis::new(&self.calendar, self.starts_on)?;
        let status = axis.index(self.status_on.max(self.starts_on))?;
        let n = self.tasks.len();
        // Intervalos abertos no fim: uma tarefa ocupa de `start` até antes de `end`.
        let (mut start, mut end) = (vec![0_u32; n], vec![0_u32; n]);
        // Marco que ocorre no fim da última predecessora, e não por data própria ou corte.
        let mut driven = vec![false; n];
        for &i in &order {
            let t = &self.tasks[i];
            if let Some(day) = t.started_on {
                start[i] = axis.index(day)?;
                end[i] = if let Some(done) = t.finished_on {
                    let last = axis.index(done)?;
                    // Trabalho em dia de folga conta até o dia útil anterior.
                    let worked = u32::from(self.calendar.works(done));
                    (last + worked).max(start[i] + u32::from(t.duration > 0 && worked > 0))
                } else {
                    // Em andamento e sem fim registrado: não termina antes do corte.
                    (start[i] + t.duration).max(status + u32::from(t.duration > 0))
                };
                continue;
            }
            let mut from = 0;
            for d in &t.after {
                from = from.max(end[at[d.task.as_str()]].saturating_add(d.lag));
            }
            let after = from;
            let mut own = 0;
            if let Some(day) = t.not_before {
                own = axis.index(day)?;
                from = from.max(own);
            }
            driven[i] = after > status && t.not_before.is_none_or(|_| after > own);
            start[i] = from.max(status);
            end[i] = start[i] + t.duration;
            if end[i] > MAX_DAYS {
                return Err(ScheduleError::Size);
            }
        }
        let finish = end.iter().copied().max().unwrap_or(0);
        let (mut latest, mut free) = (vec![finish; n], vec![u32::MAX; n]);
        for &i in order.iter().rev() {
            let latest_start = latest[i].saturating_sub(end[i] - start[i]);
            for d in &self.tasks[i].after {
                let p = at[d.task.as_str()];
                latest[p] = latest[p].min(latest_start.saturating_sub(d.lag));
                free[p] = free[p].min(start[i].saturating_sub(end[p].saturating_add(d.lag)));
            }
        }
        let mut tasks = Vec::with_capacity(n);
        for (i, t) in self.tasks.iter().enumerate() {
            let length = end[i] - start[i];
            // O realizado fora da ordem prevista pode passar do limite: folga zero.
            let limit = latest[i].max(end[i]);
            let total = limit - end[i];
            // Um marco fica no dia em que termina o que ele encerra.
            let show = |s: u32, e: u32| {
                if e > s {
                    (s, e - 1)
                } else if t.after.is_empty() || (!driven[i] && e == end[i]) {
                    (s, s)
                } else {
                    (s.saturating_sub(1), s.saturating_sub(1))
                }
            };
            let (a, b) = show(start[i], end[i]);
            let (c, d) = show(limit - length, limit);
            tasks.push(TaskDates {
                code: t.code.clone(),
                starts_on: t.started_on.map_or_else(|| axis.day(a), Ok)?,
                ends_on: t.finished_on.map_or_else(|| axis.day(b), Ok)?,
                latest_start: axis.day(c)?,
                latest_end: axis.day(d)?,
                total_slack: total,
                free_slack: free[i].min(total),
                critical: total == 0,
            });
        }
        let ends_on = tasks
            .iter()
            .map(|t| t.ends_on)
            .max()
            .unwrap_or(self.starts_on);
        Ok(SchedulePlan {
            ends_on,
            working_days: finish,
            overloads: self.overloads(&start, &end, &mut axis)?,
            tasks,
        })
    }

    /// Dias em que um recurso passa de 100%. Informa, sem mudar a previsão.
    fn overloads(
        &self,
        start: &[u32],
        end: &[u32],
        axis: &mut Axis<'_>,
    ) -> Result<Vec<Overload>, ScheduleError> {
        let mut events: BTreeMap<String, Vec<(u32, bool, rust_decimal::Decimal)>> = BTreeMap::new();
        let mut names = BTreeMap::new();
        for (i, t) in self.tasks.iter().enumerate() {
            if end[i] == start[i] || t.finished_on.is_some() {
                continue;
            }
            for r in &t.resources {
                let key = r.resource.trim().to_lowercase();
                names
                    .entry(key.clone())
                    .or_insert_with(|| r.resource.trim().to_owned());
                let share = r.share.value().as_decimal();
                let list = events.entry(key).or_default();
                list.push((start[i], true, share));
                list.push((end[i], false, share));
            }
        }
        let full = rust_decimal::Decimal::from(100);
        let mut out = Vec::new();
        for (key, mut list) in events {
            // Saídas antes das entradas no mesmo dia.
            list.sort_by_key(|e| (e.0, e.1));
            let mut load = rust_decimal::Decimal::ZERO;
            let mut open: Option<(u32, rust_decimal::Decimal)> = None;
            let mut i = 0;
            while i < list.len() {
                let day = list[i].0;
                while i < list.len() && list[i].0 == day {
                    load += if list[i].1 { list[i].2 } else { -list[i].2 };
                    i += 1;
                }
                match (&mut open, load > full) {
                    (None, true) => open = Some((day, load)),
                    (Some((_, peak)), true) => *peak = (*peak).max(load),
                    (Some((from, peak)), false) => {
                        out.push(Overload {
                            resource: names[&key].clone(),
                            from: axis.day(*from)?,
                            to: axis.day(day - 1)?,
                            share: peak.normalize().to_string(),
                        });
                        open = None;
                    }
                    (None, false) => {}
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(v: &str) -> CivilDate {
        v.parse().unwrap()
    }
    fn task(code: &str, duration: u32, after: &[&str]) -> Task {
        Task {
            code: code.into(),
            name: format!("Tarefa {code}"),
            duration,
            after: after
                .iter()
                .map(|t| Dependency {
                    task: (*t).into(),
                    lag: 0,
                })
                .collect(),
            not_before: None,
            resources: vec![],
            started_on: None,
            finished_on: None,
        }
    }
    /// 2030-07-01 é segunda-feira.
    fn schedule(tasks: Vec<Task>) -> ScheduleInput {
        ScheduleInput {
            starts_on: day("2030-07-01"),
            status_on: day("2030-07-01"),
            calendar: WorkCalendar {
                working: [true, true, true, true, true, false, false],
                holidays: BTreeSet::new(),
            },
            tasks,
        }
    }
    fn dates(plan: &SchedulePlan, code: &str) -> (String, String) {
        let t = plan.tasks.iter().find(|t| t.code == code).unwrap();
        (t.starts_on.to_string(), t.ends_on.to_string())
    }

    #[test]
    fn a_sequence_of_two_and_three_days_takes_five() {
        let plan = schedule(vec![task("A", 2, &[]), task("B", 3, &["A"])])
            .plan()
            .unwrap();
        assert_eq!(plan.working_days, 5);
        assert_eq!(plan.ends_on, day("2030-07-05"));
        assert_eq!(dates(&plan, "B").0, "2030-07-03");
        assert!(plan.tasks.iter().all(|t| t.critical));
    }

    #[test]
    fn a_cycle_is_refused_naming_its_tasks() {
        let error = schedule(vec![
            task("X", 1, &[]),
            task("A", 1, &["B", "X"]),
            task("B", 1, &["A"]),
        ])
        .plan()
        .unwrap_err();
        assert_eq!(error, ScheduleError::Cycle("A → B → A".into()));
        assert!(matches!(
            schedule(vec![task("A", 1, &["A"])]).plan(),
            Err(ScheduleError::Cycle(p)) if p == "A → A"
        ));
        assert!(matches!(
            schedule(vec![task("A", 1, &["Z"])]).plan(),
            Err(ScheduleError::Missing(..))
        ));
        assert!(matches!(
            schedule(vec![task("A", 1, &[]), task("A", 1, &[])]).plan(),
            Err(ScheduleError::Duplicate(_))
        ));
    }

    #[test]
    fn weekends_holidays_and_milestones_follow_the_declared_calendar() {
        let mut s = schedule(vec![
            task("A", 5, &[]),
            task("M", 0, &["A"]),
            task("B", 1, &["M"]),
        ]);
        s.calendar.holidays.insert(day("2030-07-03"));
        let plan = s.plan().unwrap();
        // Com feriado na quarta, cinco dias terminam na segunda seguinte.
        assert_eq!(dates(&plan, "A").1, "2030-07-08");
        assert_eq!(
            dates(&plan, "M"),
            ("2030-07-08".into(), "2030-07-08".into())
        );
        assert_eq!(dates(&plan, "B").0, "2030-07-09");
        s.calendar.working = [true; 7];
        s.calendar.holidays.clear();
        assert_eq!(dates(&s.plan().unwrap(), "A").1, "2030-07-05");
        s.calendar.working = [false; 7];
        assert_eq!(s.plan(), Err(ScheduleError::Calendar));
        let mut late = schedule(vec![task("A", 1, &[])]);
        late.starts_on = day("2030-07-06");
        assert_eq!(dates(&late.plan().unwrap(), "A").0, "2030-07-08");
    }

    #[test]
    fn slack_and_critical_path_come_from_the_network() {
        let plan = schedule(vec![
            task("A", 1, &[]),
            task("B", 5, &["A"]),
            task("C", 2, &["A"]),
            task("D", 1, &["C"]),
            task("E", 1, &["B", "D"]),
        ])
        .plan()
        .unwrap();
        let slack = plan
            .tasks
            .iter()
            .map(|t| (t.total_slack, t.free_slack, t.critical))
            .collect::<Vec<_>>();
        assert_eq!(
            slack,
            [
                (0, 0, true),
                (0, 0, true),
                (2, 0, false),
                (2, 2, false),
                (0, 0, true)
            ]
        );
        assert_eq!(plan.working_days, 7);
        assert_eq!(plan.tasks[2].latest_end, day("2030-07-05"));
    }

    #[test]
    fn a_late_predecessor_moves_the_forecast_only_forward() {
        let mut s = schedule(vec![task("A", 2, &[]), task("B", 3, &["A"])]);
        s.status_on = day("2030-07-10");
        s.tasks[0].started_on = Some(day("2030-07-01"));
        s.tasks[0].finished_on = Some(day("2030-07-08"));
        let plan = s.plan().unwrap();
        assert_eq!(
            dates(&plan, "A"),
            ("2030-07-01".into(), "2030-07-08".into())
        );
        // B não começou e não pode aparecer antes do corte.
        assert_eq!(
            dates(&plan, "B"),
            ("2030-07-10".into(), "2030-07-12".into())
        );
        s.tasks[0].finished_on = None;
        assert_eq!(dates(&s.plan().unwrap(), "A").1, "2030-07-10");
        s.tasks[0].finished_on = Some(day("2030-07-11"));
        assert!(matches!(s.plan(), Err(ScheduleError::Actual(_))));
    }

    #[test]
    fn overload_is_reported_and_does_not_change_dates() {
        let mut s = schedule(vec![
            task("A", 3, &[]),
            task("B", 2, &[]),
            task("C", 1, &["A"]),
        ]);
        let before = s.plan().unwrap();
        for (i, (name, share)) in [("Equipe 1", "60"), ("equipe 1", "50"), ("Equipe 1", "100")]
            .into_iter()
            .enumerate()
        {
            s.tasks[i].resources.push(Assignment {
                resource: name.into(),
                share: share.parse().unwrap(),
            });
        }
        let plan = s.plan().unwrap();
        assert_eq!(plan.tasks, before.tasks);
        assert_eq!(
            plan.overloads,
            [Overload {
                resource: "Equipe 1".into(),
                from: day("2030-07-01"),
                to: day("2030-07-02"),
                share: "110".into(),
            }]
        );
    }

    #[test]
    fn lag_and_earliest_date_are_respected() {
        let mut s = schedule(vec![task("A", 1, &[]), task("B", 1, &["A"])]);
        s.tasks[1].after[0].lag = 2;
        assert_eq!(dates(&s.plan().unwrap(), "B").0, "2030-07-04");
        s.tasks[1].not_before = Some(day("2030-07-06"));
        assert_eq!(dates(&s.plan().unwrap(), "B").0, "2030-07-08");
    }

    #[test]
    fn a_milestone_respects_its_own_date_and_the_status_date() {
        let mut s = schedule(vec![task("A", 2, &[]), task("M", 0, &["A"])]);
        let held = dates(&s.plan().unwrap(), "A").1;
        assert_eq!(dates(&s.plan().unwrap(), "M").0, held);
        s.tasks[1].not_before = Some(day("2030-07-15"));
        let plan = s.plan().unwrap();
        assert_eq!(dates(&plan, "M").0, "2030-07-15");
        assert_eq!(plan.ends_on, day("2030-07-15"));
        s.tasks[1].not_before = None;
        s.tasks[0].started_on = Some(day("2030-07-01"));
        s.tasks[0].finished_on = Some(day("2030-07-02"));
        s.status_on = day("2030-07-10");
        assert_eq!(dates(&s.plan().unwrap(), "M").0, "2030-07-10");
    }
}
