-- Additive after meta_json migration. The current row remains the latest version.
CREATE TABLE IF NOT EXISTS moment_history (
    revision INTEGER PRIMARY KEY,
    source TEXT NOT NULL,
    id TEXT NOT NULL,
    replaced_at_ms INTEGER NOT NULL,
    author_id TEXT NOT NULL,
    author_name TEXT NOT NULL,
    timestamp_ms INTEGER NOT NULL,
    content TEXT NOT NULL,
    media_json TEXT NOT NULL,
    likes_json TEXT NOT NULL,
    comments_json TEXT NOT NULL,
    meta_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS moment_history_feed ON moment_history(source,id,revision);

-- Capture the previous state in the writer's own transaction, including writes
-- from an already running desktop. Avoid churn from CDN credentials and retries.
CREATE TRIGGER IF NOT EXISTS moments_before_change_v1 BEFORE UPDATE ON unified_moments
WHEN OLD.content IS NOT NEW.content OR OLD.author_id IS NOT NEW.author_id
  OR OLD.author_name IS NOT NEW.author_name OR OLD.timestamp_ms IS NOT NEW.timestamp_ms
  OR OLD.likes_json IS NOT NEW.likes_json OR OLD.comments_json IS NOT NEW.comments_json
  OR (OLD.meta_json IS NOT NEW.meta_json AND
      json_extract(OLD.meta_json,'$.location','$.link_title','$.link_url','$.content_style')
        IS NOT json_extract(NEW.meta_json,'$.location','$.link_title','$.link_url','$.content_style'))
  OR (OLD.media_json IS NOT NEW.media_json AND (
      json_array_length(OLD.media_json) <> json_array_length(NEW.media_json)
      OR EXISTS (
          SELECT 1 FROM json_each(OLD.media_json) a JOIN json_each(NEW.media_json) b ON a.key=b.key
          WHERE json_extract(a.value,'$.kind','$.sns_media_id','$.md5')
             IS NOT json_extract(b.value,'$.kind','$.sns_media_id','$.md5')
          OR (a.value->>'local_path' IS NOT NULL AND a.value->>'local_path' IS NOT b.value->>'local_path')
          OR (a.value->>'source_local_path' IS NOT NULL AND a.value->>'source_local_path' IS NOT b.value->>'source_local_path')
          OR (a.value->>'thumb_local_path' IS NOT NULL AND a.value->>'thumb_local_path' IS NOT b.value->>'thumb_local_path')
          OR (a.value->>'sns_media_id' IS NULL AND a.value->>'md5' IS NULL AND
            substr(a.value->>'url',1,instr((a.value->>'url')||'?','?')-1)
              IS NOT substr(b.value->>'url',1,instr((b.value->>'url')||'?','?')-1))
      )))
BEGIN
    INSERT INTO moment_history (source,id,replaced_at_ms,author_id,author_name,timestamp_ms,
                                content,media_json,likes_json,comments_json,meta_json)
    VALUES (OLD.source,OLD.id,CAST(unixepoch('subsec')*1000 AS INTEGER),
            OLD.author_id,OLD.author_name,OLD.timestamp_ms,OLD.content,
            (SELECT json_group_array(json_object(
                'kind',value->>'kind','sns_media_id',value->>'sns_media_id','md5',value->>'md5',
                'local_path',value->>'local_path','source_local_path',value->>'source_local_path',
                'thumb_local_path',value->>'thumb_local_path','cache_local_path',value->>'cache_local_path'
            )) FROM json_each(OLD.media_json)),
            OLD.likes_json,OLD.comments_json,
            json_object('location',OLD.meta_json->>'location','link_title',OLD.meta_json->>'link_title',
                        'link_url',OLD.meta_json->>'link_url','content_style',OLD.meta_json->>'content_style'));
END;
