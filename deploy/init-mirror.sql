-- Debian's unprivileged uid 65534 is named nobody in both images.
-- Peer authentication on the shared socket grants only this database role.
CREATE ROLE nobody LOGIN;
GRANT CREATE ON SCHEMA public TO nobody;
