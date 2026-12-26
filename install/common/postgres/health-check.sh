#!/bin/sh

set -e

sudo -u wikijump pg_isready -d wikijump

sudo -u wikijump pg_isready -d wikijump -h localhost -p 5432
