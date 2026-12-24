-- One row for each installation and day. There is no column for an address, a
-- browser or the time of arrival.
CREATE TABLE IF NOT EXISTS reports (
  id TEXT NOT NULL,
  day TEXT NOT NULL,
  version TEXT NOT NULL,
  os TEXT NOT NULL,
  arch TEXT NOT NULL,
  card TEXT,
  card_gb INTEGER,
  model TEXT NOT NULL,
  voice TEXT NOT NULL,
  hearing TEXT NOT NULL,
  onboarding INTEGER,
  counts TEXT NOT NULL,
  PRIMARY KEY (id, day)
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS reports_by_day ON reports (day);
