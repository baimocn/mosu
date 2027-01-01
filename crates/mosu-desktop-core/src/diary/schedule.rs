//! One application timer, persistent leases across windows, restarts and processes.
use super::{
    drafts::{Draft, Library, db_err},
    parse_day,
};
use chrono::{DateTime, Local, Timelike};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;

#[derive(Debug, Serialize, Default)]
pub struct Schedule {
    pub enabled: bool,
    pub hour: u8,
    pub since: String,
    pub style: String,
    pub last: String,
}
#[derive(Debug)]
pub struct Job {
    pub date: String,
    pub style: String,
    lease: i64,
}
impl Library {
    pub fn schedule(&self) -> Result<Schedule, String> {
        let mut cfg = self
            .0
            .query_row(
                "SELECT enabled,hour,since,style FROM diary_timer WHERE id=1",
                [],
                |r| {
                    Ok(Schedule {
                        enabled: r.get(0)?,
                        hour: r.get(1)?,
                        since: r.get(2)?,
                        style: r.get(3)?,
                        last: String::new(),
                    })
                },
            )
            .optional()
            .map_err(db_err)?
            .unwrap_or(Schedule {
                hour: 2,
                ..Default::default()
            });
        cfg.last = self
            .0
            .query_row(
                "SELECT date||' · '||status FROM diary_jobs ORDER BY date DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(db_err)?
            .unwrap_or_default();
        Ok(cfg)
    }
    pub fn configure(&self, enabled: bool, hour: u8, style: &str) -> Result<Schedule, String> {
        if hour > 23 || style.chars().count() > 800 {
            return Err("请检查自动整理时间和文风长度".into());
        }
        self.0.execute("INSERT INTO diary_timer VALUES(1,?1,?2,?3,?4) ON CONFLICT(id) DO UPDATE SET enabled=?1,hour=?2,style=?4,since=CASE WHEN enabled=1 THEN since ELSE ?3 END",
            params![enabled,hour,Local::now().date_naive().to_string(),style]).map_err(db_err)?;
        self.schedule()
    }

    pub fn claim(&mut self, now: DateTime<Local>) -> Result<Option<Job>, String> {
        let cfg = self.schedule()?;
        if !cfg.enabled {
            return Ok(None);
        }
        let mut day = parse_day(&cfg.since)?;
        let today = now.date_naive();
        let until = if now.hour() >= cfg.hour as u32 {
            today
        } else {
            today.pred_opt().ok_or("日期无效")?
        };
        if day >= until {
            return Ok(None);
        }
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let lease = now.timestamp() + 600;
        while day < until {
            let key = day.to_string();
            let n = tx
                .execute(
                    "INSERT INTO diary_jobs(date,attempts,next,status)
              SELECT ?1,1,?2,'整理中' WHERE NOT EXISTS(SELECT 1 FROM drafts WHERE date=?1)
              ON CONFLICT(date) DO UPDATE SET attempts=attempts+1,next=?2,status='整理中'
              WHERE next<=?3 AND attempts<3 AND status<>'完成'",
                    params![key, lease, now.timestamp()],
                )
                .map_err(db_err)?;
            if n == 1 {
                tx.commit().map_err(db_err)?;
                return Ok(Some(Job {
                    date: key,
                    style: cfg.style,
                    lease,
                }));
            }
            day = day.succ_opt().ok_or("日期无效")?;
        }
        Ok(None)
    }

    pub fn finish(
        &mut self,
        job: &Job,
        result: Result<Option<&Draft>, String>,
    ) -> Result<(), String> {
        let tx = self
            .0
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db_err)?;
        let status = match &result {
            Ok(Some(_)) => "完成",
            Ok(None) => "暂无素材",
            Err(_) => "失败",
        };
        // Journal and task completion must commit together. Never replace a manual draft.
        let changed=tx.execute("UPDATE diary_jobs SET status=CASE WHEN ?1='完成' OR attempts>=3 THEN ?1 ELSE ?1||'，稍后重试' END,next=?2 WHERE date=?3 AND next=?4 AND status='整理中' AND EXISTS(SELECT 1 FROM diary_timer WHERE enabled=1 AND since<=?3)",params![status,job.lease+if matches!(result,Ok(None)){21600}else{300},job.date,job.lease]).map_err(db_err)?;
        if changed == 1
            && let Ok(Some(d)) = result
        {
            if !d.auto || d.date != job.date {
                return Err("日记任务日期不匹配".into());
            }
            tx.execute("INSERT INTO drafts(date,body) SELECT ?1,?2 WHERE NOT EXISTS(SELECT 1 FROM drafts WHERE date=?1)",params![d.date,serde_json::to_string(d).map_err(|e|e.to_string())?]).map_err(db_err)?;
        }
        tx.commit().map_err(db_err)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Days, Duration, TimeZone};
    #[test]
    fn opt_in_cutoff_backlog_restart_and_interruption() {
        let home = tempfile::tempdir().unwrap();
        let mut db = Library::open(home.path(), false).unwrap();
        let today = Local::now().date_naive();
        let time = Local
            .from_local_datetime(&(today + Days::new(1)).and_hms_opt(3, 0, 0).unwrap())
            .earliest()
            .unwrap();
        assert!(db.claim(time).unwrap().is_none());
        db.configure(true, 3, "简短").unwrap();
        assert!(db.claim(time - Duration::minutes(1)).unwrap().is_none());
        let job = db.claim(time).unwrap().unwrap();
        assert_eq!(job.date, today.to_string());
        let mut other = Library::open(home.path(), false).unwrap();
        assert!(other.claim(time).unwrap().is_none());
        db.finish(&job, Err("超时".into())).unwrap();
        let retry = other.claim(time + Duration::minutes(16)).unwrap().unwrap();
        let d = Draft {
            auto: true,
            date: job.date.clone(),
            created: 0,
            paragraphs: vec![],
            basis: vec![],
        };
        other.finish(&retry, Ok(Some(&d))).unwrap();
        db.finish(&job, Ok(Some(&d))).unwrap();
        assert_eq!(db.drafts(&job.date).unwrap().len(), 1);
        let later = time + Days::new(3);
        let pending = db.claim(later).unwrap().unwrap();
        assert_eq!(pending.date, (today + Days::new(1)).to_string());
        other.configure(false, 3, "").unwrap();
        db.finish(&pending, Ok(None)).unwrap();
        assert!(db.claim(later).unwrap().is_none());
    }
}
