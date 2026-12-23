+++
id = "dev"
kind = "terminal"
title = "Dev server"
parent = "root"
order = 7
+++
python3 -m http.server 5173 --bind 127.0.0.1 --directory site
