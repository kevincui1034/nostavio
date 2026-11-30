module github.com/juno-marsh/harbor-cli/v2

go 1.23

require (
	github.com/jackc/pgx/v5 v5.7.1
	google.golang.org/grpc v1.68.0 // the RPC layer
	github.com/prometheus/client_golang v1.20.5
	github.com/fictional/berthing v0.2.0
	golang.org/x/sync v0.10.0 // indirect
)

require github.com/redis/go-redis/v9 v9.7.0

require github.com/stripe/stripe-go/v81 v81.0.0 // indirect
