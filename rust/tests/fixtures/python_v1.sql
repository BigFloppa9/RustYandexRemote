BEGIN TRANSACTION;
CREATE TABLE actions (
                request_id TEXT PRIMARY KEY, user_id INTEGER NOT NULL, station TEXT NOT NULL,
                action TEXT NOT NULL, status TEXT NOT NULL, created REAL NOT NULL);
INSERT INTO "actions" VALUES('synthetic:1',200001,'living_room','volume','running',1700000000.0);
CREATE TABLE claims (
                user_id INTEGER PRIMARY KEY, username TEXT NOT NULL, role TEXT NOT NULL,
                created REAL NOT NULL);
CREATE TABLE dialogs (station TEXT NOT NULL, question TEXT NOT NULL, answer TEXT NOT NULL, created REAL NOT NULL);
CREATE TABLE invites (
                username TEXT PRIMARY KEY, role TEXT NOT NULL, expires REAL NOT NULL);
CREATE TABLE members (
                user_id INTEGER PRIMARY KEY, role TEXT NOT NULL CHECK(role IN ('viewer','operator')));
INSERT INTO "members" VALUES(200001,'operator');
CREATE TABLE selection (user_id INTEGER PRIMARY KEY, station TEXT NOT NULL);
INSERT INTO "selection" VALUES(200001,'living_room');
CREATE TABLE suggestions (user_id INTEGER NOT NULL, text TEXT NOT NULL, created REAL NOT NULL);
CREATE TABLE timers (
                id TEXT PRIMARY KEY, user_id INTEGER NOT NULL, chat_id INTEGER NOT NULL,
                station TEXT NOT NULL, due REAL NOT NULL, status TEXT NOT NULL);
INSERT INTO "timers" VALUES('fixture1',200001,200001,'living_room',2000000000.0,'pending');
COMMIT;
