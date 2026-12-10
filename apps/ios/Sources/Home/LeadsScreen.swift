import SwiftUI

struct LeadsScreen: View {
    let core: CoreRuntime

    var body: some View {
        List {
            if let view = core.view, let list = view.home?.list {
                if let failure = view.live.failure(in: view.live.board, view.live.agents) {
                    RequestErrorView(error: failure, presentation: list.repos.isEmpty ? .region : .inline, recover: core.recover)
                } else if list.leadCount == nil {
                    SledRunView("Loading agents")
                } else if list.leadCount == 0 {
                    Text("No leads")
                }
                ForEach(list.repos, id: \.repository) { repo in
                    if !repo.rows.isEmpty {
                        Section(repo.label) {
                            ForEach(repo.rows, id: \.key) { lead in
                                NavigationLink(value: HomeDestination.message(lead.key)) {
                                    VStack(alignment: .leading) {
                                        Text(lead.title).font(.headline)
                                        Text(lead.secondary).foregroundStyle(.secondary)
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                SledRunView("Loading leads")
            }
        }
        .navigationTitle("Leads")
    }
}
