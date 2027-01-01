use rusqlite::Connection;

#[test]
fn revisions_follow_meaningful_changes_only() {
    let db = Connection::open_in_memory().unwrap();
    mosu_index::schema::init_schema(&db).unwrap();
    db.execute_batch(r#"INSERT INTO unified_moments(source,id,author_id,author_name,timestamp_ms,content,media_json)
        VALUES('wechat','1','a','n',1,'before','[{"kind":"image","url":"https://example.org/a?k=secret","token":"secret","enc_key":"secret","local_path":"old.jpg"}]');
        UPDATE unified_moments SET media_json=json_set(media_json,'$[0].url','https://example.org/a?k=new','$[0].archive_failure.attempts',2),
        meta_json='{"archive_queued_at_ms":3}';"#).unwrap();
    let count = || {
        db.query_row("SELECT count(*) FROM moment_history", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert_eq!(count(), 0);
    db.execute_batch("BEGIN; UPDATE unified_moments SET content='transient'; ROLLBACK;")
        .unwrap();
    assert_eq!(count(), 0);
    db.execute_batch(
        "UPDATE unified_moments SET content='after'; UPDATE unified_moments SET content='after';",
    )
    .unwrap();
    assert_eq!(count(), 1);
    let (content, media, ts): (String, String, i64) = db
        .query_row(
            "SELECT content,media_json,replaced_at_ms FROM moment_history",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(content, "before");
    assert!(
        ts > 0
            && media.contains("old.jpg")
            && !media.contains("secret")
            && !media.contains("https")
    );
    db.execute_batch("UPDATE unified_moments SET media_json=json_set(media_json,'$[0].local_path','new.jpg'); UPDATE unified_moments SET likes_json='[1]';").unwrap();
    assert_eq!(count(), 3);
}
