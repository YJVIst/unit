-- One managed agent per SSH endpoint; duplicate entries would overwrite each other's credentials.
CREATE UNIQUE INDEX servers_endpoint ON servers(host,ssh_port) WHERE NOT deleted;
